// SPDX-License-Identifier: GPL-3.0-or-later
//! The window of a call, straight on Wayland. The call itself runs in a thread of its own (`call`);
//! the window hears what happens and says what the person wants. What it shows is made in `view`,
//! drawn in `paint` and put on the screen in `layers`; what Wayland says arrives in `wayland`.
//! Pictures of the guest go from the decoder to the compositor without passing through here.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use amsel_core::call::{Command, Commands, Event, Front, Message};
use amsel_core::link::{PAGE, page_ok};
use amsel_core::media::Source;
use amsel_core::net::{Devices, End, mailbox};
use amsel_core::trouble::{Level, Rule, Step, Timeline};
use amsel_core::ways::Reach;
use anyhow::{Context, Result};
use calloop::EventLoop;
use calloop::channel::{Event as Arrival, Sender, channel};
use calloop_wayland_source::WaylandSource;
use gettextrs::gettext;
use smithay_client_toolkit::seat::keyboard::Keysym;
use wayland_client::Connection;
use wayland_client::globals::registry_queue_init;

use crate::contactwindow;
use crate::firewall;
use crate::font::Font;
use crate::health::{self, Health, Mood, Remedy, Values};
use crate::layers::{Layer, Spread, Video};
use crate::media::{self, MissingElement, Own};
use crate::page;
use crate::paint::{Pen, Rect, framed, onto};
use crate::platform::{self, Desktop};
use crate::relaywindow::{Desk, Door};
use crate::sheet::STEPS;
use crate::sound::Sound;
use crate::theme::Files;
use crate::view::{self, Firewall, Go, Id, Model, PARTS, Panel, Part, Scene, Sheet, View, minutes};
use crate::wayland::{self, Wayland};
use crate::{
    Options, Printer, TEST, a11y, complain, debuglog, fill, guest_report, locale_dir, open_report, outside,
    report, sandbox, told, way,
};

pub const APP: &str = "io.github.Weegee.Amsel";

/// The buttons stay this long after the last movement.
const HIDE_AFTER: Duration = Duration::from_secs(4);
/// And this long while one of them has the keyboard.
const HIDE_FOCUSED: Duration = Duration::from_secs(10);
/// The hint how to get the buttons back stands this long after they went.
const PEEK: Duration = Duration::from_millis(3500);
const TOAST: Duration = Duration::from_secs(8);
/// Set once the step about contacts was seen.
const TOUR_CONTACTS: &str = "tour-contacts";
pub(crate) const COPIED: Duration = Duration::from_secs(2);
const TIP_AFTER: Duration = Duration::from_millis(500);
const LOOK_AT_THEME: Duration = Duration::from_secs(3);

/// What the call tells the window, owned so that it can change threads.
enum Notice {
    /// What became of the notification to a contact.
    Rung(bool, String),
    Link(String, Reach),
    /// From the clipboard, for the field with the guest page.
    Pasted(String),
    /// The way the call takes.
    Path(&'static str),
    /// Nobody came while the link was valid.
    Expired,
    /// The person was asked about the firewall: whether guests get in now.
    Firewall(bool),
    Ringing,
    Code(String),
    Accepted,
    FirstFrame,
    Interrupted(bool),
    /// Which devices of the other side are on.
    Theirs(Devices),
    Toast(String),
    Trouble(&'static Rule, Step),
    Values(Values),
    CameraFailed,
    Own(Own),
    /// A small copy of the guest's picture, BGRA.
    Small(Vec<u8>),
    Finished(Result<Ended, String>),
}

/// How a call ended.
struct Ended {
    end: Option<End>,
    seconds: Option<f64>,
    rang: bool,
}

/// Passes what happens to the terminal and to the window, and keeps the way it told last.
struct Relay(Printer, Sender<Notice>, Option<&'static str>);

impl Front for Relay {
    fn event(&mut self, event: Event<'_>) {
        let notice = match &event {
            Event::Link { url, reach, .. } => Some(Notice::Link((*url).to_string(), *reach)),
            Event::Connected { code, .. } => Some(Notice::Code((*code).to_string())),
            // Only a guest is asked before it connects.
            Event::Ready => None,
            Event::Ringing { .. } => Some(Notice::Ringing),
            Event::Accepted => Some(Notice::Accepted),
            Event::FirstFrame { .. } => Some(Notice::FirstFrame),
            Event::Interrupted => Some(Notice::Interrupted(true)),
            Event::Resumed => Some(Notice::Interrupted(false)),
            Event::Trouble { rule, step } => Some(Notice::Trouble(rule, *step)),
            Event::GuestReport => Some(Notice::Toast(guest_report())),
            Event::Theirs(devices) => Some(Notice::Theirs(*devices)),
            Event::ReportArrived | Event::ReportMissed => None,
            Event::Stats(stats) => {
                let path = stats.quality.path.filter(|path| self.2 != Some(*path));
                if let Some(path) = path {
                    self.2 = Some(path);
                    let _ = self.1.send(Notice::Path(path));
                }
                Some(Notice::Values(Values::of(stats)))
            }
            Event::CameraFailed(_) => Some(Notice::CameraFailed),
            Event::Expired => Some(Notice::Expired),
            Event::Refused(_) => None,
        };
        if let Some(notice) = notice {
            let _ = self.1.send(notice);
        }
        self.0.event(event);
    }
}

/// A camera: what to open, and its name for the screen.
struct Camera {
    device: String,
    name: String,
}

/// The device files of video4linux, in their order.
fn video_devices() -> Vec<PathBuf> {
    let mut found: Vec<(u32, PathBuf)> = std::fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let number = entry.file_name().to_str()?.strip_prefix("video")?.parse().ok()?;
            Some((number, entry.path()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

/// Those which deliver pictures.
fn cameras(devices: &[PathBuf]) -> Vec<Camera> {
    devices
        .iter()
        .filter_map(|path| {
            let device = path.to_str()?.to_string();
            if !media::is_camera(&device) {
                return None;
            }
            let node = path.file_name()?.to_str()?;
            let name = std::fs::read_to_string(format!("/sys/class/video4linux/{node}/name"))
                .map(|n| n.trim().to_string())
                .unwrap_or_else(|_| device.clone());
            Some(Camera { device, name })
        })
        .collect()
}

/// The desktop is reached over Wayland and PipeWire only: the sandbox forbids the session bus, so
/// that no library waits for it.
fn prepare_environment() {
    // SAFETY: before any other thread exists.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "disabled:") };
}

pub fn run(options: Options, signal: Arc<AtomicUsize>, log: &debuglog::Log) -> ExitCode {
    a11y::start_early();
    // Before the program gives up the right to start others, and with the desktop still in reach.
    let door = (Door::new("relay", ""), Door::new("contact", &options.named_page));
    let gate = options.firewall.filter(firewall::Found::is_usual).and_then(|_| firewall::Door::new());
    prepare_environment();
    let devices = video_devices();
    let listener = open_report();
    // The restrictions close the settings of Amsel to the window.
    let font = Font::chosen(|name| std::env::var_os(name));
    // Before any library starts a thread, which would keep the rights it was born with. The
    // connections to the desktop, to PipeWire and to the GPU are made right after.
    let conf = page::settings_file(|name| std::env::var_os(name));
    let restricted = sandbox::files(&sandbox::Needs {
        // One file for both.
        settings: options.page_file.clone().or_else(|| conf.clone()),
        records: crate::records_folder(),
        cameras: devices.clone(),
        translations: locale_dir(),
        window: true,
        log: log.folder(),
    });
    report::serve(listener, options.timeline.clone());
    log.write_from_now_on();
    let Ok(connection) = Connection::connect_to_env() else {
        tracing::error!(target: "amsel::window", "desktop.missing");
        complain(
            &gettext("No Wayland desktop was found."),
            &gettext("With --no-window a call runs without a window."),
        );
        return ExitCode::FAILURE;
    };
    if let Err(status) = crate::gstreamer_ready() {
        return status;
    }
    match window(options, signal.clone(), restricted, devices, connection, (door, gate, font)) {
        Ok(failed) => match (signal.load(Relaxed), failed) {
            (0, false) => ExitCode::SUCCESS,
            (0, true) => ExitCode::FAILURE,
            (n, _) => ExitCode::from(128 + n as u8),
        },
        Err(error) => {
            let said = format!("{error:#}");
            tracing::error!(target: "amsel::window", error = said.as_str(), "window.failed");
            match error.downcast_ref() {
                Some(MissingElement(name, package)) => complain(
                    &fill(gettext("GStreamer cannot find “{}”."), &[name]),
                    &fill(gettext("Check that the package {} is installed."), &[package]),
                ),
                None => complain(
                    &fill(gettext("The window cannot be shown: {}"), &[&said]),
                    &gettext("With --no-window a call runs without a window."),
                ),
            }
            ExitCode::FAILURE
        }
    }
}

/// Shows the window until it is closed. Says whether the call failed.
fn window(
    options: Options,
    signal: Arc<AtomicUsize>,
    restricted: &'static str,
    devices: Vec<PathBuf>,
    connection: Connection,
    (door, gate, font): ((Door, Door), Option<firewall::Door>, Font),
) -> Result<bool> {
    let (events, wayland) = open(connection, "Amsel", wayland::SIZE)?;
    let (tell, notices) = channel::<Notice>();
    let hear = |arrival, _: &mut (), app: &mut App| {
        if let Arrival::Msg(notice) = arrival {
            app.hear(notice);
        }
    };
    events.handle().insert_source(notices, hear).map_err(|e| e.error).context("notices")?;

    let teller = tell.clone();
    let small = move |copy| drop(teller.send(Notice::Small(copy)));
    // Below everything but the window itself.
    let base = wayland.layers.window();
    let video = Video::new(&wayland.layers, options.software, small)?;
    let printer = (options.json && options.stats).then(|| options.printer());
    let camera = options.camera.as_deref();
    let mut app = App::new(printer, camera, wayland, Some(video), base, (cameras(&devices), font));
    (app.door, app.contacts_door) = door;
    // The contact who is called has been told the link.
    app.gave_link = options.contact.is_some();
    app.listen(&events, a11y::early())?;
    app.timeline = options.timeline.clone();
    app.model.told = options.told.clone();
    app.model.firewall = options.firewall.and_then(|found| match gate {
        Some(_) => Some(Firewall::Ask { sure: found.scope.is_some() && !found.assumed }),
        None => (!found.assumed).then(|| Firewall::Tell(firewall::warning(found))),
    });
    // A rule which was set once is doubted only when nobody gets in.
    app.model.firewall_later =
        firewall::remembered(firewall::LATER) || options.firewall.is_some_and(|found| found.assumed);
    app.settings = options.page_file.clone();
    app.conf = page::settings_file(|name| std::env::var_os(name));
    app.model.exchange = options.exchange;
    app.model.guest = app.settings.is_some().then(view::Guest::default);
    app.tell_pasted = Some(tell.clone());
    app.gate = gate;
    if let Some(gate) = &mut app.gate {
        let tell = tell.clone();
        gate.listen(move |allowed| drop(tell.send(Notice::Firewall(allowed))));
    }
    // Before a camera or a guest is asked for anything: without sound there is no call.
    match Sound::connect(|| {}) {
        Ok(sound) => {
            let sound = Arc::new(sound);
            app.sound = Some(sound.clone());
            app.start_call(&options, sound, signal, restricted, tell);
            app.first_time();
        }
        Err(e) => {
            let what = gettext("Amsel cannot reach PipeWire, which carries the sound.");
            let said = e.to_string();
            tracing::error!(target: "amsel::window", error = said.as_str(), "pipewire.failed");
            complain(&what, &said);
            app.finish(Err(what));
        }
    }
    show(events, app)
}

/// The window for the servers of the user, without a call.
pub fn servers(connection: Connection) -> Result<()> {
    let (events, wayland) = open(connection, &gettext("Your own servers"), (620, 360))?;
    let (tell, answers) = channel();
    let hear = |arrival, _: &mut (), app: &mut App| {
        if let Arrival::Msg(answer) = arrival {
            app.answered(answer);
        }
    };
    events.handle().insert_source(answers, hear).map_err(|e| e.error).context("answers")?;
    let base = wayland.layers.window();
    let font = Font::chosen(|name| std::env::var_os(name));
    let mut app = App::new(None, None, wayland, None, base, (Vec::new(), font));
    app.title = gettext("Your own servers");
    app.listen(&events, a11y::Reader::start())?;
    app.model.view = View::Servers;
    // There is no call to end before it closes.
    app.finished = true;
    app.open_servers(Desk::new(tell));
    show(events, app).map(drop)
}

/// The window for the contacts of the user, without a call.
pub fn contacts(connection: Connection, page: String) -> Result<()> {
    let title = gettext("Contacts");
    let (events, wayland) = open(connection, &title, (760, 560))?;
    let (tell, answers) = channel();
    let hear = |arrival, _: &mut (), app: &mut App| {
        if let Arrival::Msg(answer) = arrival {
            app.contact_answered(answer);
        }
    };
    events.handle().insert_source(answers, hear).map_err(|e| e.error).context("answers")?;
    let base = wayland.layers.window();
    let font = Font::chosen(|name| std::env::var_os(name));
    let mut app = App::new(None, None, wayland, None, base, (Vec::new(), font));
    app.title = title;
    app.listen(&events, a11y::Reader::start())?;
    app.model.view = View::Contacts;
    // There is no call to end before it closes.
    app.finished = true;
    app.open_contacts(contactwindow::Desk::new(tell, page));
    show(events, app).map(drop)
}

fn open(connection: Connection, title: &str, size: (i32, i32)) -> Result<(EventLoop<'static, App>, Wayland)> {
    let events: EventLoop<'static, App> = EventLoop::try_new()?;
    let (globals, queue) = registry_queue_init::<App>(&connection)?;
    let hand = queue.handle();
    let source = WaylandSource::new(connection.clone(), queue);
    source.insert(events.handle()).map_err(|e| e.error).context("Wayland")?;
    let wayland = Wayland::new(&globals, &hand, &connection, events.handle(), title, size)?;
    Ok((events, wayland))
}

/// Shows it until it is closed.
fn show(mut events: EventLoop<'static, App>, mut app: App) -> Result<bool> {
    while !app.done {
        let pause = app.deadline().saturating_duration_since(Instant::now());
        events.dispatch(Some(pause), &mut app)?;
        app.tick();
        app.render()?;
    }
    Ok(app.failed)
}

/// The window as a screen reader hears it.
impl App {
    fn listen(&mut self, events: &EventLoop<'static, App>, mut reader: a11y::Reader) -> Result<()> {
        let (tell, heard) = channel::<a11y::Said>();
        let hear = |arrival, _: &mut (), app: &mut App| {
            if let Arrival::Msg(said) = arrival {
                app.asked(said);
            }
        };
        events.handle().insert_source(heard, hear).map_err(|e| e.error).context("screen reader")?;
        reader.listen(move |said| {
            let _ = tell.send(said);
        });
        self.reader = reader;
        Ok(())
    }

    fn asked(&mut self, said: a11y::Said) {
        match said {
            a11y::Said::On => {
                self.reader.on = true;
                self.reader.forget();
                self.dirty = true;
            }
            a11y::Said::Off => self.reader.on = false,
            a11y::Said::Press(number) => self.reached(number, true),
            a11y::Said::Focus(number) => self.reached(number, false),
        }
    }

    /// Does what a click or a key would do, for something which is there and can be used now.
    fn reached(&mut self, number: u64, press: bool) {
        let Some(&(_, id)) = self.told.iter().find(|(n, _)| *n == number) else { return };
        if self.closing {
            return;
        }
        self.wake();
        self.dirty = true;
        // A field for typing has nothing to press: the keyboard goes there.
        if press && !id.typed() {
            self.act(id);
        } else {
            self.model.focus = Some(id);
            self.model.focus_visible = true;
        }
    }

    /// Says what the window shows, with the buttons also while they are out of sight.
    fn tell(&mut self) {
        if !self.reader.on {
            return;
        }
        let chrome = std::mem::replace(&mut self.model.chrome, true);
        let scene = view::scene(&self.model, &self.pen, self.wayland.size);
        self.model.chrome = chrome;
        let mut shown = view::tree::shown(&scene, &self.model, &self.title);
        shown.focused = self.wayland.focused;
        self.told = view::tree::reachable(&scene, &shown);
        self.reader.show(&shown);
    }
}

/// What the person did, for the debug log. Device names are written only with redaction off.
fn record(command: &Command) {
    let (name, on, device) = match command {
        Command::Accept => ("accept", None, None),
        Command::HangUp => ("hangup", None, None),
        Command::Microphone(on) => ("microphone", Some(*on), None),
        Command::Camera(on) => ("camera", Some(*on), None),
        Command::ChooseCamera(device) => ("camera.chosen", None, Some(device.as_str())),
        Command::ChooseMicrophone(node) => ("microphone.chosen", None, node.as_deref()),
        Command::ChooseSpeaker(node) => ("speaker.chosen", None, node.as_deref()),
        Command::RemoveNoise(on) => ("noise.removal", Some(*on), None),
        Command::Exchange(on) => ("report.exchange", Some(*on), None),
        Command::Report(_) => ("report", None, None),
    };
    tracing::info!(target: "amsel::window", reason = name, on, device, "command");
}

fn state_file(name: &str) -> Option<PathBuf> {
    sandbox::state_dir().map(|d| d.join(name))
}

/// Remembers a setting as a file which is there or not.
fn remember(name: &str, there: bool) {
    if let Some(file) = state_file(name) {
        let _ = if there { std::fs::write(file, b"1\n") } else { std::fs::remove_file(file) };
    }
}

/// The window with everything it remembers.
pub struct App {
    /// The settings file, where the guest page may be changed here.
    settings: Option<PathBuf>,
    /// The settings file for what else is chosen here; None without a home folder.
    conf: Option<PathBuf>,
    tell_pasted: Option<Sender<Notice>>,
    // First, so that the sink is gone before the connection it draws through.
    /// Only a window with a call has pictures.
    video: Option<Video>,
    pub wayland: Wayland,
    surfaces: [Option<Layer>; PARTS],
    /// What is on the screen, and the scale it was drawn for.
    drawn: [Option<(Panel, f64)>; PARTS],
    pub pen: Pen,
    theme: Files,
    pub model: Model,
    pub scene: Scene,
    /// Opens the window for the servers of the user.
    door: Door,
    /// Opens the window for contacts.
    contacts_door: Door,
    /// The link was copied, or sent to a contact.
    gave_link: bool,
    /// What the window for contacts knows beside what it shows.
    pub contacts: Option<contactwindow::Desk>,
    /// Asks for the rule of the firewall, if this program may.
    gate: Option<firewall::Door>,
    /// What that window works with.
    pub desk: Option<Desk>,
    /// How high it wanted to be so far.
    liked: f64,
    /// Who the address is told to.
    reach: Reach,
    /// Says where the keyboard is, with `--json --stats` only.
    focus_printer: Option<Printer>,
    /// What it said last: whether the menu was open, and on what the keyboard was.
    focus_said: Option<(bool, Option<Id>)>,
    dirty: bool,
    post: Option<Commands>,
    sound: Option<Arc<Sound>>,
    /// Device files of the cameras in the model.
    cameras: Vec<String>,
    /// The last minutes of the call, for the report.
    timeline: Arc<Mutex<Timeline>>,
    last_own: Option<Own>,
    own_busy: Arc<AtomicBool>,
    last_small: Option<Vec<u8>>,
    pub pointer: Option<(f64, f64)>,
    /// Where the own picture was taken.
    drag: Option<(f64, f64)>,
    moved: Instant,
    toast_until: Option<Instant>,
    copied_until: Option<Instant>,
    tip_at: Option<Instant>,
    theme_at: Instant,
    seconds: u64,
    /// The call is over, or there never was one.
    finished: bool,
    closing: bool,
    failed: bool,
    done: bool,
    /// What went wrong on the way to the compositor; it ends the window.
    trouble: Option<anyhow::Error>,
    reader: a11y::Reader,
    /// What a screen reader may press, by the number it knows.
    told: Vec<(u64, Id)>,
    title: String,
}

/// What the call says, and what the person wants of it.
impl App {
    fn new(
        focus_printer: Option<Printer>,
        camera: Option<&str>,
        wayland: Wayland,
        video: Option<Video>,
        base: Layer,
        (cameras, font): (Vec<Camera>, Font),
    ) -> App {
        let mut base = Some(base);
        let surfaces =
            std::array::from_fn(|n| if n == 0 { base.take() } else { Some(wayland.layers.layer()) });
        let mut theme = Files::new(font);
        let chosen = camera.and_then(|d| cameras.iter().position(|c| c.device == d));
        let offers_camera = camera.is_some() || !cameras.is_empty();
        let there = |name| state_file(name).is_some_and(|file| file.exists());
        let model = Model {
            view: View::Wait,
            url: String::new(),
            copied: false,
            code: String::new(),
            checked: false,
            microphone: true,
            camera: offers_camera,
            offers_camera,
            own_picture: false,
            cameras: cameras.iter().map(|c| c.name.clone()).collect(),
            chosen: chosen.unwrap_or(0),
            microphones: Vec::new(),
            speakers: Vec::new(),
            microphone_node: None,
            speaker_node: None,
            accepted: None,
            picture: false,
            video: None,
            interrupted: false,
            theirs: Devices::default(),
            toast: None,
            health: Health::default(),
            advanced: there("advanced"),
            dim_light: false,
            swapped: false,
            corner: 3,
            // On unless the person switched it off; the file marks that.
            remove_noise: !there("keep-noise"),
            exchange: true,
            always: there("always-show"),
            hint: !there("no-hint"),
            chrome: true,
            peek: false,
            menu: false,
            list: None,
            sheet: None,
            step: 0,
            settings: false,
            focus: Some(Id::Copy),
            focus_visible: false,
            hover: None,
            pressed: None,
            tip: None,
            scroll: [0.0; 2],
            reason: String::new(),
            duration: None,
            error: String::new(),
            told: Vec::new(),
            offers_servers: true,
            way: None,
            expired: false,
            servers: None,
            contacts: None,
            offers_contacts: true,
            rung: None,
            guest: None,
            firewall: None,
            firewall_later: false,
        };
        App {
            video,
            wayland,
            surfaces,
            drawn: std::array::from_fn(|_| None),
            pen: Pen::new(theme.read()),
            theme,
            model,
            scene: Scene::default(),
            door: Door::default(),
            contacts_door: Door::default(),
            gave_link: false,
            contacts: None,
            gate: None,
            desk: None,
            settings: None,
            conf: None,
            tell_pasted: None,
            liked: 0.0,
            reach: Reach::default(),
            focus_printer,
            focus_said: None,
            dirty: true,
            post: None,
            sound: None,
            cameras: cameras.into_iter().map(|c| c.device).collect(),
            timeline: Arc::default(),
            last_own: None,
            own_busy: Arc::default(),
            last_small: None,
            pointer: None,
            drag: None,
            moved: Instant::now(),
            toast_until: None,
            copied_until: None,
            tip_at: None,
            theme_at: Instant::now() + LOOK_AT_THEME,
            seconds: 0,
            finished: false,
            closing: false,
            failed: false,
            done: false,
            trouble: None,
            reader: a11y::Reader::default(),
            told: Vec::new(),
            title: "Amsel".into(),
        }
    }

    fn start_call(
        &mut self,
        options: &Options,
        sound: Arc<Sound>,
        signal: Arc<AtomicUsize>,
        restricted: &'static str,
        tell: Sender<Notice>,
    ) {
        let (post, inbox) = match mailbox::<Message>() {
            Ok(mail) => mail,
            Err(e) => return self.finish(Err(e.to_string())),
        };
        self.post = Some(post.clone());
        let source = match options.camera.as_deref() {
            Some(TEST) => Source::Test,
            Some(device) => Source::Camera(device.into()),
            None => match self.cameras.first() {
                Some(camera) => Source::Camera(camera.clone()),
                None => Source::Black,
            },
        };
        let mut settings = options.settings(source, true);
        settings.remove_noise = self.model.remove_noise;
        settings.exchange = self.model.exchange;
        let mut relay = Relay(options.printer(), tell.clone(), None);
        let rung = tell.clone();
        relay.0.heard = Some(Box::new(move |good, text| drop(rung.send(Notice::Rung(good, text)))));
        // One own picture at a time is on its way to the window; more would only queue up.
        let (busy, teller) = (self.own_busy.clone(), tell.clone());
        let show = move |own| {
            if !busy.swap(true, Relaxed) {
                let _ = teller.send(Notice::Own(own));
            }
        };
        let desktop = Desktop {
            software: options.software,
            picture: self.video.as_ref().map(|video| video.sink.clone()),
            own: Some(Arc::new(show)),
            audio: Some(sound),
            restricted,
        };
        let thread = std::thread::Builder::new().name("call".into()).spawn(move || {
            let result = platform::run(&settings, desktop, (post, inbox), &signal, &mut relay);
            let ended = match result {
                Ok(outcome) => {
                    relay.0.ended(&outcome);
                    let seconds = outcome.summary.map(|s| s.seconds);
                    Ok(Ended { end: outcome.end, seconds, rang: outcome.rang })
                }
                Err(e) => {
                    relay.0.failed(&e);
                    Err(format!("{e:#}"))
                }
            };
            let _ = tell.send(Notice::Finished(ended));
        });
        if let Err(e) = thread {
            self.finish(Err(e.to_string()));
        }
    }

    fn send(&self, command: Command) {
        record(&command);
        if let Some(post) = &self.post {
            post.send(Message::Command(command));
        }
    }

    fn hear(&mut self, notice: Notice) {
        self.dirty |= !matches!(notice, Notice::Own(_) | Notice::Small(_) | Notice::Values(_));
        match notice {
            Notice::Link(url, reach) => {
                (self.model.url, self.reach) = (url, reach);
                self.model.told.extend(outside(reach));
            }
            Notice::Pasted(what) => {
                if let Some(guest) = &mut self.model.guest {
                    guest.field.put(&what);
                    guest.problem = None;
                }
            }
            Notice::Path(path) => self.model.way = Some(way(path, self.reach)),
            Notice::Expired => self.model.expired = true,
            Notice::Firewall(true) => {
                self.model.firewall = Some(Firewall::Done);
                // Only from the button which is gone now, not out of the settings or a sheet.
                let link = self.model.view == View::Wait && !self.model.settings;
                if link && self.model.sheet.is_none() {
                    self.model.focus = Some(Id::Copy);
                }
            }
            Notice::Firewall(false) => self.model.firewall = Some(Firewall::Failed),
            Notice::Code(code) => {
                self.model.checked &= self.model.code == code;
                self.model.code = code;
            }
            Notice::Ringing => {
                self.end_tour();
                self.model.settings = false;
                // Help or check code would lie over “Accept” and “Decline”.
                self.close_all();
                // Who is asking comes before anything else.
                if self.model.sheet == Some(Sheet::Page) {
                    self.close_sheet();
                }
                self.model.view = View::Ring;
                // Not on “Accept”: a key pressed by chance must not open the microphone.
                self.model.focus = Some(Id::Microphone);
                self.wayland.ask_for_attention();
            }
            Notice::Accepted => {
                self.close_all();
                self.model.view = View::Call;
                self.model.accepted = Some(Instant::now());
                self.model.focus = Some(Id::Microphone);
                self.wayland.layers.stay_awake(true);
                self.wake();
            }
            Notice::FirstFrame => {
                self.model.picture = true;
                self.model.video = self.video.as_ref().and_then(Video::size);
                self.wake();
            }
            Notice::Interrupted(now) => {
                self.model.interrupted = now;
                self.wake();
            }
            Notice::Theirs(devices) => self.model.theirs = devices,
            Notice::Toast(what) => self.toast(None, what),
            Notice::Trouble(rule, step) => self.trouble(rule, step),
            Notice::Rung(good, text) => self.model.rung = Some((good, text)),
            Notice::Values(values) => {
                self.model.health.measured(values);
                self.dirty |= self.model.advanced || self.model.sheet == Some(Sheet::State);
            }
            Notice::CameraFailed => {
                self.model.camera = false;
                self.camera_changed();
                let what = gettext("The camera cannot be opened. Another program may use it.");
                self.toast(Some(Mood::Warn), what);
            }
            Notice::Own(own) => self.show_own(own),
            Notice::Small(small) => {
                let size = self.video.as_ref().and_then(Video::size);
                self.dirty |= std::mem::replace(&mut self.model.video, size) != size;
                self.last_small = Some(small);
                self.fill_bars();
            }
            Notice::Finished(ended) => self.finish(ended),
        }
        // Whoever asks, or what went wrong, comes before the guest page.
        if self.model.view != View::Wait && self.model.sheet == Some(Sheet::Page) {
            self.model.sheet = None;
        }
    }

    fn toast(&mut self, mood: Option<Mood>, what: String) {
        self.model.toast = Some((mood, what));
        self.toast_until = Some(Instant::now() + TOAST);
    }

    /// A card stays until the trouble is over or put away; everything else is a short word.
    fn trouble(&mut self, rule: &'static Rule, step: Step) {
        let clock = gstreamer::glib::DateTime::now_local().and_then(|now| now.format("%T"));
        self.model.health.step(rule, step, clock.map(Into::into).unwrap_or_default());
        let Some(what) = told(rule, step) else { return };
        match step {
            Step::Over { .. } => self.toast(Some(Mood::Good), what),
            _ if rule.level == Level::Hint => self.toast(Some(Mood::Warn), what),
            _ => {}
        }
        if self.model.view == View::Call {
            self.wake();
        }
    }

    /// Does what the card offers.
    fn remedy(&mut self) {
        match self.model.health.card().and_then(health::remedy) {
            Some((Remedy::ChooseMicrophone, _)) => {
                self.open_menu();
                self.act(Id::MenuMicrophone);
            }
            Some((Remedy::RestartCamera, _)) => {
                self.send(Command::Camera(false));
                self.send(Command::Camera(self.model.camera));
            }
            None => {}
        }
    }

    fn finish(&mut self, ended: Result<Ended, String>) {
        self.end_tour();
        self.close_all();
        self.finished = true;
        self.dirty = true;
        self.wayland.layers.stay_awake(false);
        let accepted = self.model.accepted.take().is_some();
        if self.closing {
            self.failed = ended.is_err();
            self.done = true;
            return;
        }
        self.model.focus = Some(Id::Close);
        self.model.copied = false;
        match ended {
            Ok(ended) => {
                self.model.reason = match ended.end {
                    Some(End::Guest) if !accepted && ended.rang => {
                        gettext("Your guest left before you accepted.")
                    }
                    Some(End::Guest) => gettext("Your guest hung up."),
                    Some(End::Lost) => gettext("The connection was lost."),
                    None if !accepted => gettext("You declined the call."),
                    None => gettext("You hung up."),
                };
                let seconds = ended.seconds.filter(|_| accepted);
                self.model.duration = seconds.map(|s| fill(gettext("Duration {}"), &[&minutes(s as u64)]));
                self.model.view = View::Ended;
                // Stopped by a signal while still waiting.
                self.done = ended.end.is_none() && !ended.rang;
            }
            Err(what) => {
                self.failed = true;
                self.model.error = what;
                if self.model.expired {
                    self.model.error = format!(
                        "{}\n{}",
                        gettext("Nobody joined within 60 minutes, so the link has expired."),
                        gettext(
                            "If your guest saw “No connection”, set up a server which helps, then call again.",
                        )
                    );
                    self.model.focus = Some(Id::SetUp);
                }
                self.model.view = View::Error;
            }
        }
    }

    /// Hang up, or close the window if there is no call to end.
    fn leave(&mut self) {
        match self.finished || self.model.view == View::Wait {
            true => self.close(),
            false => self.send(Command::HangUp),
        }
    }

    /// The window goes. A call ends first; the program does when it is over.
    pub fn close(&mut self) {
        if self.finished {
            self.done = true;
        } else if !std::mem::replace(&mut self.closing, true) {
            self.send(Command::HangUp);
            if let Some(video) = &mut self.video {
                video.clear(&self.wayland.layers);
            }
            if let Some(base) = &mut self.surfaces[Part::Base as usize] {
                self.wayland.layers.hide(base);
            }
            self.wayland.layers.pump();
        }
    }

    fn copy(&mut self, what: String) {
        if !what.is_empty() {
            self.wayland.copy(what);
            self.model.copied = true;
            self.copied_until = Some(Instant::now() + COPIED);
        }
    }

    fn toggle_microphone(&mut self) {
        self.model.microphone = !self.model.microphone;
        self.send(Command::Microphone(self.model.microphone));
        self.wake();
    }

    fn toggle_camera(&mut self) {
        if self.model.offers_camera {
            self.model.camera = !self.model.camera;
            self.send(Command::Camera(self.model.camera));
            self.camera_changed();
        }
    }

    fn camera_changed(&mut self) {
        if !self.model.camera {
            if self.model.swapped {
                self.swap();
            }
            self.model.dim_light = false;
            self.model.own_picture = false;
            self.last_own = None;
        }
        self.wake();
    }

    /// Exchanges the small and the large picture, in a running call only.
    fn swap(&mut self) {
        if self.model.view != View::Call || (!self.model.camera && !self.model.swapped) {
            return;
        }
        self.model.swapped = !self.model.swapped;
        self.dirty = true;
        // The small one lies above the strip with the buttons, the large one below it.
        let layers = &self.wayland.layers;
        if let [Some(strip), Some(own)] = [Part::Strip, Part::Own].map(|p| self.surfaces[p as usize].as_ref())
        {
            layers.restack(own, !self.model.swapped, strip);
            if let Some(video) = &self.video {
                layers.restack(&video.host, self.model.swapped, strip);
            }
        }
        self.fill_bars();
    }
}

/// What is on the screen, and when it changes by itself.
impl App {
    /// The buttons come back and stay for a while.
    pub fn wake(&mut self) {
        self.moved = Instant::now();
        self.reveal(true, false);
    }

    fn reveal(&mut self, chrome: bool, peek: bool) {
        if (self.model.chrome, self.model.peek) != (chrome, peek) {
            (self.model.chrome, self.model.peek) = (chrome, peek);
            self.dirty = true;
            self.wayland.cursor(chrome);
        }
    }

    /// Whether the buttons stay: there is nothing else to see, or they are in use.
    fn busy(&self) -> bool {
        let model = &self.model;
        model.always
            || !model.picture
            || model.step > 0
            || model.sheet.is_some()
            || model.menu
            || model.health.card().is_some()
            || self.pointer.is_some_and(|at| self.scene.buttons.is_some_and(|b| b.contains(at)))
    }

    fn hide_after(&self) -> Duration {
        if self.model.focus_visible { HIDE_FOCUSED } else { HIDE_AFTER }
    }

    /// Whether a time has come, which then counts once.
    fn due(when: &mut Option<Instant>) -> bool {
        when.take_if(|when| *when <= Instant::now()).is_some()
    }

    fn tick(&mut self) {
        if self.theme_at <= Instant::now() {
            self.theme_at = Instant::now() + LOOK_AT_THEME;
            if let Some(theme) = self.theme.changed() {
                self.pen = Pen::new(theme);
                self.forget();
            }
        }
        if App::due(&mut self.toast_until) {
            self.model.toast = None;
            self.dirty = true;
        }
        if App::due(&mut self.copied_until) {
            self.model.copied = false;
            self.dirty = true;
        }
        if App::due(&mut self.tip_at) {
            self.model.tip = self.model.hover;
            self.dirty = true;
        }
        let Some(accepted) = self.model.accepted else { return };
        let (idle, after) = (self.moved.elapsed(), self.hide_after());
        let hide = !self.busy() && idle >= after;
        if hide {
            self.model.focus_visible = false;
        }
        self.reveal(!hide, hide && self.model.hint && idle < after + PEEK);
        let seconds = accepted.elapsed().as_secs();
        if self.model.chrome && self.seconds != seconds {
            self.seconds = seconds;
            self.dirty = true;
        }
    }

    /// When something is to happen without anybody asking for it.
    fn deadline(&self) -> Instant {
        let now = Instant::now();
        let mut next = self.theme_at;
        let times = [self.toast_until, self.copied_until, self.tip_at];
        if let Some(accepted) = self.model.accepted {
            if self.model.chrome {
                next = next.min(accepted + Duration::from_secs(self.seconds + 1));
            }
            let hides = self.moved + self.hide_after();
            next = [hides, hides + PEEK].into_iter().filter(|at| *at > now).fold(next, Instant::min);
        }
        times.into_iter().flatten().fold(next, Instant::min)
    }

    /// Everything has to be drawn again.
    pub fn forget(&mut self) {
        for (_, scale) in self.drawn.iter_mut().flatten() {
            *scale = 0.0;
        }
        self.dirty = true;
    }

    pub fn changed(&mut self) {
        self.dirty = true;
    }

    fn check(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.trouble.get_or_insert(error);
        }
    }

    /// The scene for the state, with everything scrolled no further than it goes.
    fn compose(&mut self) -> Scene {
        let size = self.wayland.size;
        let mut scene = view::scene(&self.model, &self.pen, size);
        let limits = scene.scroll;
        let mut again = false;
        for (now, limit) in self.model.scroll.iter_mut().zip(limits) {
            if *now > limit {
                *now = limit;
                again = true;
            }
        }
        let reachable = scene.reachable();
        if !reachable.is_empty() && !self.model.focus.is_some_and(|id| reachable.contains(&id)) {
            // Never on “Remove” by chance.
            let name = reachable.iter().find(|id| **id == Id::Name);
            self.model.focus = name.or(reachable.first()).copied();
            again = true;
        }
        if again {
            scene = view::scene(&self.model, &self.pen, size);
        }
        self.report_focus();
        scene
    }

    /// With `--json --stats`: says where the keyboard is each time it moves.
    fn report_focus(&mut self) {
        let now = (self.model.menu, self.model.focus);
        if let Some(printer) = &self.focus_printer
            && self.focus_said != Some(now)
        {
            self.focus_said = Some(now);
            let widget = now.1.map(|id| format!("{id:?}").to_lowercase());
            printer.event_json(
                serde_json::json!({"event": "focus", "menu": now.0, "widget": widget}).to_string(),
            );
        }
    }

    fn render(&mut self) -> Result<()> {
        if let Some(trouble) = self.trouble.take() {
            return Err(trouble);
        }
        if self.closing || !self.wayland.configured || !std::mem::take(&mut self.dirty) {
            return Ok(());
        }
        let mut scene = self.compose();
        let needs = (scene.needs.0.ceil() as i32, scene.needs.1.ceil() as i32);
        if self.wayland.needs(needs) {
            scene = self.compose();
        }
        if scene.likes > self.liked {
            self.liked = scene.likes;
            if self.wayland.grow(self.liked.ceil() as i32) {
                scene = self.compose();
            }
        }
        self.scene = scene;
        self.tell();
        let (size, scale) = (self.wayland.size, self.wayland.scale);
        let mut moved = self.wayland.shape();
        let mut own = false;
        for (n, before) in self.drawn.iter_mut().enumerate() {
            let Some(layer) = self.surfaces[n].as_mut() else { continue };
            let layers = &mut self.wayland.layers;
            let Some(panel) = self.scene.panels.iter().find(|p| p.part as usize == n) else {
                if before.take().is_some() {
                    layers.hide(layer);
                }
                continue;
            };
            let old = before.as_ref().filter(|(old, _)| old.at == panel.at);
            if old.is_none() {
                layers.place(layer, panel.at.x as i32, panel.at.y as i32);
                moved = true;
            }
            let same = |(old, drawn): &&(Panel, f64)| {
                *drawn == scale
                    && old.items == panel.items
                    && old.flat == panel.flat
                    && old.live == panel.live
            };
            if old.filter(same).is_none() {
                if panel.live {
                    own = true;
                } else {
                    draw(layers, layer, panel, &self.pen, scale)?;
                }
            }
            *before = Some((panel.clone(), scale));
        }
        if own {
            self.draw_own()?;
        }
        let place = self.scene.video.filter(|_| self.model.picture);
        if let Some(video) = &mut self.video
            && (video.put(&mut self.wayland.layers, place)? || moved)
        {
            self.fill_bars();
        }
        self.wayland.layers.done();
        // What lies under a resting pointer may be something else now.
        self.look_under();
        tracing::trace!(width = size.0, height = size.1, "window.drawn");
        Ok(())
    }

    fn show_own(&mut self, own: Own) {
        self.own_busy.store(false, Relaxed);
        if !self.model.camera || self.closing || self.finished {
            return;
        }
        let dim = own.dim && self.model.accepted.is_some();
        if !self.model.own_picture || self.model.dim_light != dim {
            self.model.own_picture = true;
            self.model.dim_light = dim;
            self.dirty = true;
        }
        self.last_own = Some(own);
        let drawn = self.draw_own();
        self.check(drawn);
        self.wayland.layers.pump();
    }

    /// Puts the last own picture where the scene wants it, without drawing anything else.
    fn draw_own(&mut self) -> Result<()> {
        let at = Part::Own as usize;
        let (Some((panel, _)), Some(own)) = (&self.drawn[at], &self.last_own) else { return Ok(()) };
        let Some(layer) = self.surfaces[at].as_mut().filter(|_| panel.live) else { return Ok(()) };
        let (_, _, width, height) = panel.at.whole();
        let from = (own.width, own.height);
        let large = self.model.swapped;
        let scale = self.wayland.scale;
        // The large one is left to the compositor: 30 times a second a whole window is too much here.
        let pixels = if large { from } else { on_screen((width, height), scale) };
        let solid = Some(if large { 0 } else { 12 });
        let spread = Spread { pixels, on_screen: (width, height), part: None, solid };
        let mut bgra = own.rgba.clone();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        self.wayland.layers.show(layer, spread, |to| match large {
            true => to.copy_from_slice(&bgra),
            false => onto(to, pixels, scale, (0, 0), |cr| {
                framed(cr, bgra, from, Rect::new(0.0, 0.0, width.into(), height.into()));
            }),
        })
    }

    /// The bars beside the picture of the guest show the same picture, soft and dark.
    fn fill_bars(&mut self) {
        let Some(video) = &mut self.video else { return };
        let size = self.wayland.size;
        let window = Rect::new(0.0, 0.0, size.0.into(), size.1.into());
        let bars = self.model.view == View::Call
            && self.model.picture
            && !self.model.swapped
            && !self.closing
            && video.leaves_bars(window);
        match &self.last_small {
            Some(small) if bars => {
                let filled = video.fill(&mut self.wayland.layers, small, size, self.wayland.scale);
                self.check(filled);
            }
            _ => video.clear(&self.wayland.layers),
        }
        self.wayland.layers.pump();
    }
}

/// How many pixels of the screen a place takes.
fn on_screen((width, height): (i32, i32), scale: f64) -> (i32, i32) {
    let side = |side: i32| (f64::from(side) * scale).round().max(1.0) as i32;
    (side(width), side(height))
}

/// Draws a part of the window onto its surface.
fn draw(
    layers: &mut crate::layers::Layers,
    layer: &mut Layer,
    panel: &Panel,
    pen: &Pen,
    scale: f64,
) -> Result<()> {
    let (x, y, width, height) = panel.at.whole();
    let base = panel.part == Part::Base;
    let solid = base.then_some(0);
    if let Some(colour) = panel.flat {
        let spread = Spread { pixels: (1, 1), on_screen: (width, height), part: None, solid };
        let byte = |v: f64| (v * colour[3] * 255.0).round() as u8;
        let pixel = [byte(colour[2]), byte(colour[1]), byte(colour[0]), byte(1.0)];
        return layers.show(layer, spread, |to| to.copy_from_slice(&pixel));
    }
    let pixels = on_screen((width, height), scale);
    let spread = Spread { pixels, on_screen: (width, height), part: None, solid };
    layers.show(layer, spread, |to| {
        onto(to, pixels, scale, (x, y), |cr| {
            if base {
                let [r, g, b, _] = pen.theme.card;
                cr.set_source_rgb(r, g, b);
                let _ = cr.paint();
            }
            pen.draw(cr, &panel.items);
        });
    })
}

/// What the person does with pointer, finger and keys.
impl App {
    fn look_under(&mut self) {
        let hover = self.pointer.and_then(|at| self.scene.hit(at)).map(|control| control.id);
        if hover != self.model.hover {
            self.model.hover = hover;
            self.model.tip = None;
            self.tip_at = hover.map(|_| Instant::now() + TIP_AFTER);
            self.dirty = true;
        }
    }

    pub fn point(&mut self, at: (f64, f64)) {
        let before = self.pointer.replace(at);
        // What appears under a resting pointer may report a motion too.
        if before.is_none_or(|(x, y)| (x - at.0).abs() + (y - at.1).abs() > 1.0) {
            self.wake();
        }
        self.look_under();
    }

    pub fn point_away(&mut self) {
        self.pointer = None;
        self.model.pressed = None;
        self.drag = None;
        self.look_under();
    }

    /// False if there is nothing to press here.
    pub fn press(&mut self, at: (f64, f64)) -> bool {
        self.pointer = Some(at);
        self.wake();
        self.model.focus_visible = false;
        self.model.tip = None;
        self.tip_at = None;
        self.dirty = true;
        let inside = |part| self.scene.panel(part).is_some_and(|panel| panel.body.contains(at));
        if self.model.list.is_some() && !inside(Part::List) {
            self.close_list();
            return true;
        }
        if self.model.menu && !inside(Part::Popup) && !inside(Part::List) {
            self.close_menu();
            return true;
        }
        let Some(control) = self.scene.hit(at).filter(|control| control.enabled) else {
            return self.model.sheet.is_some() || self.model.step > 0 || inside(Part::List);
        };
        let id = control.id;
        self.model.pressed = Some(id);
        match id {
            Id::Own => self.drag = Some(at),
            _ => self.model.focus = Some(id),
        }
        if id.typed() {
            self.put_cursor(id, at.0);
        }
        true
    }

    pub fn release(&mut self, at: (f64, f64)) {
        let Some(id) = self.model.pressed.take() else { return };
        self.dirty = true;
        if let Some(from) = self.drag.take() {
            if (at.0 - from.0).hypot(at.1 - from.1) < 8.0 {
                return self.swap();
            }
            let (width, height) = self.wayland.size;
            let right = at.0 > f64::from(width) / 2.0;
            let bottom = at.1 > f64::from(height) / 2.0;
            self.model.corner = usize::from(right) + 2 * usize::from(bottom);
        } else if self.scene.hit(at).is_some_and(|control| control.id == id) {
            self.act(id);
        }
    }

    pub fn scroll(&mut self, by: f64) {
        let which = usize::from(self.model.list.is_some());
        let to = (self.model.scroll[which] + by).clamp(0.0, self.scene.scroll[which]);
        if to != self.model.scroll[which] {
            self.model.scroll[which] = to;
            self.model.tip = None;
            self.dirty = true;
        }
    }

    /// Puts the clipboard into the field with the guest page.
    pub(crate) fn paste_page(&self) {
        if let Some(tell) = self.tell_pasted.clone() {
            self.wayland.paste(move |what| drop(tell.send(Notice::Pasted(what))));
        }
    }

    pub(crate) fn act(&mut self, id: Id) {
        self.dirty = true;
        match id {
            Id::Copy => {
                self.gave_link = true;
                self.copy(self.model.url.clone());
            }
            Id::Cancel | Id::Close => self.close(),
            Id::Accept => self.accept(),
            Id::Decline | Id::HangUp => self.send(Command::HangUp),
            Id::Microphone => self.toggle_microphone(),
            Id::Camera => self.toggle_camera(),
            Id::More if self.model.menu => self.close_menu(),
            Id::More => self.open_menu(),
            Id::Lock => self.open_sheet(Sheet::Code),
            _ if self.model.view == View::Contacts => self.contact_pressed(id),
            Id::Invite | Id::Settings => {
                self.model.settings = id == Id::Settings;
                self.model.scroll = [0.0; 2];
            }
            Id::ChangePage => {
                if let Some(guest) = &mut self.model.guest {
                    guest.field = Default::default();
                    guest.field.put(self.model.url.split_once('#').map_or("", |(page, _)| page));
                    guest.field.select_all();
                    guest.problem = None;
                    self.open_sheet(Sheet::Page);
                }
            }
            Id::PageDefault => {
                if let Some(guest) = &mut self.model.guest {
                    guest.field.select_all();
                    guest.field.put(PAGE);
                    guest.problem = None;
                    self.model.focus = Some(Id::PageSave);
                }
            }
            Id::PageSave => self.save_page(),
            Id::Own => self.swap(),
            Id::MenuCamera | Id::MenuMicrophone | Id::MenuSpeaker | Id::MenuView | Id::Kind => {
                self.model.list = Some(id);
                self.model.scroll[1] = 0.0;
                self.model.focus = Some(Id::Choice(view::choices(&self.model, id).1));
            }
            Id::Choice(at) => self.choose(at),
            Id::Noise => {
                self.model.remove_noise = !self.model.remove_noise;
                remember("keep-noise", !self.model.remove_noise);
                self.send(Command::RemoveNoise(self.model.remove_noise));
            }
            Id::Reports => {
                self.model.exchange = !self.model.exchange;
                if let Some(file) = &self.conf {
                    let _ = page::save_reports(file, self.model.exchange);
                }
                self.send(Command::Exchange(self.model.exchange));
            }
            Id::Always => {
                self.model.always = !self.model.always;
                remember("always-show", self.model.always);
            }
            Id::Hint => {
                self.model.hint = !self.model.hint;
                remember("no-hint", !self.model.hint);
            }
            Id::Help => self.open_sheet(Sheet::Help),
            Id::State => self.open_sheet(Sheet::State),
            Id::Report => self.copy(report::text(&self.timeline)),
            Id::Remedy => self.remedy(),
            // The next step is to look at what happened, and to pass the report on.
            Id::NotHelped => {
                self.model.health.hide_card();
                self.open_sheet(Sheet::State);
            }
            Id::FullScreen => {
                self.close_menu();
                self.wayland.toggle_full_screen();
            }
            Id::AllowFirewall => {
                let asked = self.gate.as_mut().is_some_and(firewall::Door::ask);
                self.model.firewall = Some(if asked { Firewall::Asked } else { Firewall::Failed });
                self.model.focus = Some(Id::Copy);
            }
            Id::NotNow => {
                self.model.firewall_later = true;
                remember(firewall::LATER, true);
                self.model.focus = Some(Id::Copy);
            }
            Id::ShowServers => {
                self.door.open();
                self.model.offers_servers = false;
                self.model.focus = self.first_focus();
            }
            Id::Contacts if self.model.view == View::Wait => {
                self.contacts_door.open();
                // A link which was copied or sent may be on its way to somebody, so this window stays then.
                if !self.gave_link {
                    self.close();
                }
            }
            Id::SetUp => {
                self.door.open();
                self.close();
            }
            Id::Introduce => self.show_step(1),
            Id::Checked => {
                self.model.checked = true;
                self.close_sheet();
            }
            Id::CloseSheet => self.close_sheet(),
            Id::Step(0, _) => self.end_tour(),
            Id::Step(to, _) => self.show_step(to),
            _ => self.serve(id),
        }
    }

    fn accept(&mut self) {
        if self.model.view == View::Ring {
            self.send(Command::Accept);
        }
    }

    /// Takes a line of the open list.
    fn choose(&mut self, at: usize) {
        let Some(list) = self.model.list else { return };
        let node = |devices: &[crate::sound::Device]| {
            at.checked_sub(1).and_then(|at| devices.get(at)).map(|device| device.node.clone())
        };
        match list {
            Id::Kind => self.choose_kind(at),
            Id::MenuCamera => {
                if let Some(device) = self.cameras.get(at).filter(|_| self.model.chosen != at) {
                    let device = device.clone();
                    self.model.chosen = at;
                    self.send(Command::ChooseCamera(device));
                }
            }
            Id::MenuSpeaker => {
                self.model.speaker_node = node(&self.model.speakers);
                self.send(Command::ChooseSpeaker(self.model.speaker_node.clone()));
            }
            Id::MenuView => {
                self.model.advanced = at == 1;
                remember("advanced", self.model.advanced);
            }
            _ => {
                self.model.microphone_node = node(&self.model.microphones);
                self.send(Command::ChooseMicrophone(self.model.microphone_node.clone()));
            }
        }
        self.close_list();
    }

    fn open_menu(&mut self) {
        if let Some(sound) = &self.sound {
            let devices = sound.devices();
            (self.model.microphones, self.model.speakers) = (devices.microphones, devices.speakers);
        }
        self.model.menu = true;
        self.model.scroll = [0.0; 2];
        // The first thing in it which can be used.
        self.model.focus = None;
    }

    fn close_list(&mut self) {
        self.model.focus = self.model.list.take();
        self.dirty = true;
    }

    fn close_menu(&mut self) {
        self.model.list = None;
        if std::mem::take(&mut self.model.menu) {
            self.model.focus = Some(Id::More);
            // The buttons of a call go again instead of waiting for the keyboard.
            self.model.focus_visible &= self.model.view != View::Call;
            self.dirty = true;
        }
    }

    /// Keeps the typed guest page for good, and puts it in front of the link which is shown.
    fn save_page(&mut self) {
        let (Some(guest), Some(file)) = (&mut self.model.guest, &self.settings) else { return };
        let page = guest.field.text.trim().to_string();
        if !page_ok(&page) {
            let what = gettext("The address needs to begin with https:// and have no “#” or spaces.");
            guest.problem = Some(what);
        } else if let Err(e) = page::save(file, &page) {
            let kind = e.kind().to_string();
            tracing::warn!(target: "amsel::window", error = kind.as_str(), "settings.unsaved");
            let what = gettext("Amsel could not write {}.");
            guest.problem = Some(crate::fill(what, &[&file.display().to_string()]));
        } else {
            if let Some((_, secret)) = self.model.url.split_once('#') {
                self.model.url = format!("{page}#{secret}");
            }
            self.model.copied = false;
            return self.close_sheet();
        }
        self.model.focus = Some(Id::PageAddress);
    }

    fn open_sheet(&mut self, sheet: Sheet) {
        self.close_menu();
        self.model.sheet = Some(sheet);
        self.model.scroll = [0.0; 2];
        self.model.focus = Some(match sheet {
            Sheet::Code => Id::Checked,
            Sheet::Page => Id::PageAddress,
            Sheet::Help | Sheet::State => Id::CloseSheet,
        });
        self.wake();
        self.dirty = true;
    }

    fn close_sheet(&mut self) {
        if let Some(sheet) = self.model.sheet.take() {
            let call = self.model.view == View::Call;
            self.model.focus_visible &= !call;
            self.model.focus = match sheet {
                Sheet::Page if self.model.view == View::Wait => Some(Id::ChangePage),
                Sheet::Help if self.model.settings => Some(Id::Help),
                _ if !call => self.first_focus(),
                Sheet::Code => Some(Id::Lock),
                Sheet::Help | Sheet::State => Some(Id::More),
                Sheet::Page => self.first_focus(),
            };
            self.dirty = true;
        }
    }

    fn close_all(&mut self) {
        self.close_menu();
        self.close_sheet();
        self.model.tip = None;
        self.model.focus_visible = false;
        self.dirty = true;
    }

    fn first_focus(&self) -> Option<Id> {
        Some(match self.model.view {
            View::Wait if self.model.settings => Id::Settings,
            View::Wait => Id::Copy,
            View::Ring | View::Call => Id::Microphone,
            View::Error if self.model.expired => Id::SetUp,
            View::Ended | View::Error => Id::Close,
            View::Servers => Id::Name,
            View::Contacts => Id::NewContact,
        })
    }

    fn first_time(&mut self) {
        let seen = |mark| state_file(mark).is_some_and(|file| file.exists());
        if !seen("tour") {
            self.show_step(1);
        } else if !seen(TOUR_CONTACTS) {
            // After an update only what is new is shown.
            self.show_step(STEPS);
        }
    }

    fn show_step(&mut self, step: usize) {
        self.close_menu();
        self.close_sheet();
        self.model.step = step;
        self.model.settings = false;
        self.model.scroll = [0.0; 2];
        let next = if step < STEPS { step + 1 } else { 0 };
        self.model.focus = Some(Id::Step(next, Go::Next));
        self.wake();
        self.dirty = true;
    }

    fn end_tour(&mut self) {
        if std::mem::take(&mut self.model.step) > 0 {
            self.model.focus = self.first_focus();
            self.dirty = true;
            remember("tour", true);
            remember(TOUR_CONTACTS, true);
        }
    }

    /// Goes to the next thing the keyboard can reach, or back.
    fn step_focus(&mut self, back: bool) {
        let list = self.scene.reachable();
        if list.is_empty() {
            return;
        }
        let now = list.iter().position(|id| self.model.focus == Some(*id));
        // The first time the ring only shows where the keyboard is.
        let typing = self.model.focus.is_some_and(Id::typed);
        if let Some(now) = now.filter(|_| self.model.focus_visible || typing) {
            let next = if back { now + list.len() - 1 } else { now + 1 };
            self.model.focus = Some(list[next % list.len()]);
            self.keep_in_sight();
        }
        self.model.focus_visible = true;
        self.dirty = true;
    }

    /// Scrolls what has the keyboard into the visible part of the menu.
    fn keep_in_sight(&mut self) {
        let which = usize::from(self.model.list.is_some());
        let part = match self.model.view {
            _ if which == 1 => Part::List,
            View::Servers | View::Contacts => Part::Base,
            View::Wait if self.scene.room.is_some() && self.model.sheet.is_none() => Part::Base,
            _ => Part::Popup,
        };
        let Some(panel) = self.scene.panel(part) else { return };
        let Some(control) = self.model.focus.and_then(|id| self.scene.control(id)) else { return };
        // An entry of the sidebar stays where it is.
        if part == Part::Base && matches!(control.id, Id::Invite | Id::Contacts | Id::Settings) {
            return;
        }
        let body = self.scene.room.filter(|_| part == Part::Base).unwrap_or(panel.body.grown(-12.0));
        let above = control.at.y - body.y;
        let below = control.at.y + control.at.h - body.y - body.h;
        let by = if above < 0.0 { above } else { below.max(0.0) };
        self.scroll(by);
    }

    /// A key which only makes sense once, and those which go on while they are held.
    pub fn key(
        &mut self,
        key: Keysym,
        (ctrl, shift, alt): (bool, bool, bool),
        again: bool,
        text: Option<&str>,
    ) {
        self.wake();
        if self.model.list.is_none() && self.typed(key, (ctrl, shift, alt), text) {
            return;
        }
        self.model.tip = None;
        let page = f64::from(self.wayland.size.1) * 0.7;
        let line = self.pen.em * 3.0;
        let scrolls = self.scene.scroll[usize::from(self.model.list.is_some())] > 0.0;
        let help = matches!(self.model.sheet, Some(Sheet::Help | Sheet::State)) && scrolls;
        match key {
            Keysym::Tab => return self.step_focus(shift),
            Keysym::ISO_Left_Tab => return self.step_focus(true),
            Keysym::Down if help => return self.scroll(line),
            Keysym::Up if help => return self.scroll(-line),
            Keysym::Page_Down => return self.scroll(page),
            Keysym::Page_Up => return self.scroll(-page),
            Keysym::Home => return self.scroll(f64::MIN / 2.0),
            Keysym::End => return self.scroll(f64::MAX / 2.0),
            Keysym::Down | Keysym::Right => return self.step_focus(false),
            Keysym::Up | Keysym::Left => return self.step_focus(true),
            _ if again => return,
            Keysym::w | Keysym::q if ctrl => return self.leave(),
            Keysym::Escape if self.model.list.is_some() => return self.close_list(),
            Keysym::Escape if self.model.menu => return self.close_menu(),
            Keysym::Escape if self.model.sheet.is_some() => return self.close_sheet(),
            Keysym::Escape if self.model.settings => return self.act(Id::Invite),
            Keysym::Escape if self.model.view == View::Contacts => return self.act(Id::StopAdding),
            Keysym::Escape => return self.end_tour(),
            Keysym::Return | Keysym::KP_Enter | Keysym::space if !ctrl && !alt => {
                let focus = self.model.focus.and_then(|id| self.scene.control(id));
                if let Some(control) = focus.filter(|control| control.enabled) {
                    let id = control.id;
                    self.act(id);
                }
                return;
            }
            _ => {}
        }
        let apart = matches!(self.model.view, View::Servers | View::Contacts);
        if self.model.sheet.is_some() || self.model.step > 0 || apart {
            return;
        }
        let in_call = matches!(self.model.view, View::Ring | View::Call);
        match key {
            Keysym::Return | Keysym::KP_Enter if ctrl => self.accept(),
            Keysym::F1 if !self.finished => self.show_step(1),
            Keysym::F11 => self.wayland.toggle_full_screen(),
            Keysym::c if ctrl && self.model.view == View::Error => self.copy(self.model.error.clone()),
            _ if ctrl || alt => {}
            Keysym::f | Keysym::F => self.wayland.toggle_full_screen(),
            Keysym::m | Keysym::M if in_call => self.toggle_microphone(),
            Keysym::c | Keysym::C if in_call => self.toggle_camera(),
            // Around the window: bottom right, bottom left, top left, top right.
            Keysym::p | Keysym::P if in_call => self.model.corner = [1, 3, 0, 2][self.model.corner],
            Keysym::v | Keysym::V if in_call => self.swap(),
            Keysym::F2 if in_call => self.open_sheet(Sheet::Code),
            Keysym::i | Keysym::I if in_call => self.open_sheet(Sheet::State),
            Keysym::h | Keysym::H => self.open_sheet(Sheet::Help),
            Keysym::F10 | Keysym::Menu if in_call && !self.model.menu => {
                self.open_menu();
                self.model.focus_visible = true;
            }
            _ => {}
        }
        self.dirty = true;
    }
}
