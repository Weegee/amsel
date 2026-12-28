// SPDX-License-Identifier: GPL-3.0-or-later
//! The window of a call: GTK 4. The call itself runs in a thread of its own (`call`); the window
//! hears what happens and says what the person wants. Pictures go from the decoder to the screen
//! without passing through here.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use amsel_core::call::{Command, Commands, Event, Front, Message};
use amsel_core::media::Source;
use amsel_core::net::{End, mailbox};
use gettextrs::gettext;
use gstreamer as gst;
use gstreamer::prelude::*;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib, graphene, gsk};

use crate::media::{self, Own};
use crate::platform::{self, Desktop};
use crate::sheet::Sheet;
use crate::sound::{Device, Sound};
use crate::{Options, Printer, TEST, advice, complain, debuglog, fill, icons, locale_dir, sandbox};

const APP: &str = "io.github.Weegee.Amsel";

/// The buttons stay this long after the last movement.
const HIDE_AFTER: Duration = Duration::from_secs(4);

const STEPS: usize = 3;

/// The hint how to get the buttons back stands this long after they went.
const PEEK: Duration = Duration::from_millis(3500);

const STYLE: &str = "
.call { background-color: #000; color: #fff; }
.dim { background-color: rgba(0, 0, 0, 0.55); }
.shade { background-image: linear-gradient(to top, rgba(0, 0, 0, 0.7), rgba(0, 0, 0, 0)); min-height: 220px; }
.over { color: #fff; text-shadow: 0 1px 3px rgba(0, 0, 0, 0.9); }
button.round, menubutton.round > button {
    min-width: 58px; min-height: 58px; padding: 0; border-radius: 29px; border: none; box-shadow: none;
    background-image: none; background-color: mix(@theme_bg_color, @theme_fg_color, 0.14); color: @theme_fg_color;
}
button.round:hover, menubutton.round > button:hover {
    background-color: mix(@theme_bg_color, @theme_selected_bg_color, 0.35);
}
button.round:active, menubutton.round > button:checked {
    background-color: mix(@theme_bg_color, @theme_selected_bg_color, 0.5);
}
button.round:disabled {
    background-color: mix(@theme_bg_color, @theme_fg_color, 0.07); color: mix(@theme_bg_color, @theme_fg_color, 0.5);
}
/* Over the picture the buttons stay dark, whatever the colours of the desktop. The accent is mixed
   in only as far as the white icon stays readable on it. */
.call button.round, .call menubutton.round > button { background-color: rgba(27, 29, 34, 0.82); color: #fff; }
.call button.round:hover, .call menubutton.round > button:hover {
    background-color: mix(#1b1d22, @theme_selected_bg_color, 0.35);
}
.call button.round:active, .call menubutton.round > button:checked {
    background-color: mix(#1b1d22, @theme_selected_bg_color, 0.45);
}
.call button.round:disabled { background-color: rgba(27, 29, 34, 0.45); color: #9a9ea6; }
button.round.off, .call button.round.off {
    background-color: mix(white, @error_color, 0.3); color: mix(black, @error_color, 0.55);
}
button.round.hangup, .call button.round.hangup { background-color: #d92d20; color: #fff; }
button.round.hangup:hover, .call button.round.hangup:hover { background-color: #b42318; }
button.round:focus-visible, menubutton.round > button:focus-visible {
    outline: 3px solid @theme_selected_bg_color; outline-offset: 2px;
}
/* A white and a black edge around the ring: one of the two stands out from any picture. GTK
   draws the last shadow on top. */
.call button.round:focus-visible, .call menubutton.round > button:focus-visible {
    box-shadow: 0 0 0 7px #000, 0 0 0 2px #fff;
}
.under { font-weight: 600; font-size: 0.85em; }
.call .under { color: #fff; text-shadow: 0 1px 3px rgba(0, 0, 0, 0.9); }
.badge { background-color: rgba(20, 22, 26, 0.82); color: #fff; border-radius: 10px; padding: 6px 12px; }
.sign {
    background-color: mix(white, @error_color, 0.3); color: mix(black, @error_color, 0.55);
    border-radius: 22px; padding: 10px;
}
.own { border-radius: 12px; border: 2px solid rgba(255, 255, 255, 0.55); background-color: #15171b; }
.card { border-radius: 14px; padding: 20px; background-color: @theme_bg_color; color: @theme_fg_color;
    box-shadow: 0 8px 30px rgba(0, 0, 0, 0.45); }
.title { font-weight: 700; font-size: 1.45em; }
.digits { font-weight: 600; font-size: 2em; font-family: monospace; }
.badge button.lock { color: #fff; min-height: 30px; padding: 0 8px; }
";

/// What the call tells the window, owned so that it can change threads.
enum Notice {
    Link(String),
    Ringing,
    Code(String),
    Accepted,
    FirstFrame,
    Interrupted(bool),
    Toast(String),
    CameraFailed,
    Finished(Result<Ended, String>),
}

/// How a call ended.
struct Ended {
    end: Option<End>,
    seconds: Option<f64>,
    rang: bool,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

/// Runs `act` with the window, in its thread.
fn in_window(act: impl FnOnce(&Rc<Ui>) + Send + 'static) {
    glib::idle_add_once(move || {
        let ui = UI.with(|ui| ui.borrow().clone());
        if let Some(ui) = ui {
            act(&ui);
        }
    });
}

fn tell(notice: Notice) {
    in_window(move |ui| ui.hear(notice));
}

/// Passes what happens to the terminal and to the window.
struct Relay(Printer);

impl Front for Relay {
    fn event(&mut self, event: Event<'_>) {
        match &event {
            Event::Link { url, .. } => tell(Notice::Link((*url).to_string())),
            Event::Connected { code, .. } => tell(Notice::Code((*code).to_string())),
            // Only a guest is asked before it connects.
            Event::Ready => {}
            Event::Ringing => tell(Notice::Ringing),
            Event::Accepted => tell(Notice::Accepted),
            Event::FirstFrame { .. } => tell(Notice::FirstFrame),
            Event::Interrupted => tell(Notice::Interrupted(true)),
            Event::Resumed => tell(Notice::Interrupted(false)),
            // A window has no options to name, so the advice for the smallest size does.
            Event::Advice(cause) => tell(Notice::Toast(advice(*cause, 540))),
            Event::CameraFailed(_) => tell(Notice::CameraFailed),
            Event::Refused(_) | Event::Stats(_) | Event::Expired => {}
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

/// Everything the desktop would do over the session bus is switched off: the sandbox forbids it.
fn prepare_environment() {
    let set = [
        ("GDK_BACKEND", "wayland"),
        ("DBUS_SESSION_BUS_ADDRESS", "disabled:"),
        ("GTK_A11Y", "none"),
        ("NO_AT_BRIDGE", "1"),
        ("GSETTINGS_BACKEND", "memory"),
        ("GDK_DEBUG", "no-portals"),
    ];
    for (name, value) in set {
        // SAFETY: before any other thread exists.
        unsafe { std::env::set_var(name, value) };
    }
    if std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: as above.
        unsafe { std::env::set_var("GSK_RENDERER", "gl") };
    }
}

pub fn run(options: Options, signal: Arc<AtomicUsize>, log: &debuglog::Log) -> ExitCode {
    prepare_environment();
    let devices = video_devices();
    // Before any library starts a thread, which would keep the rights it was born with. The
    // connections to the desktop, to PipeWire and to the GPU are made right after.
    let restricted = sandbox::files(&sandbox::Needs {
        cameras: devices.clone(),
        translations: locale_dir(),
        window: true,
        log: log.folder(),
    });
    log.write_from_now_on();
    if gtk::init().is_err() {
        tracing::error!(target: "amsel::window", "desktop.missing");
        complain(
            &gettext("No Wayland desktop was found."),
            &gettext("With --no-window a call runs without a window."),
        );
        return ExitCode::FAILURE;
    }
    if let Err(status) = crate::gstreamer_ready() {
        return status;
    }
    let sink = gst::ElementFactory::make("gtk4paintablesink")
        .property("sync", false)
        .property("async", false)
        .build();
    let Ok(sink) = sink else {
        tracing::error!(target: "amsel::window", error = "gtk4paintablesink", "gstreamer.missing");
        complain(
            &fill(gettext("GStreamer cannot find “{}”."), &["gtk4paintablesink"]),
            &fill(gettext("Check that the package {} is installed."), &["gst-plugin-gtk4"]),
        );
        return ExitCode::FAILURE;
    };
    let cameras = cameras(&devices);
    let sound = Sound::connect(|| {});
    let failed = Rc::new(Cell::new(false));
    let app = gtk::Application::new(Some(APP), gtk::gio::ApplicationFlags::NON_UNIQUE);
    let start = RefCell::new(Some((options, sink, cameras, sound, signal.clone())));
    let failing = failed.clone();
    app.connect_activate(move |app| {
        let Some((options, sink, cameras, sound, signal)) = start.borrow_mut().take() else { return };
        style();
        match sound {
            Ok(sound) => {
                let ui = Ui::new(app, &options, &sink, cameras, Arc::new(sound), failing.clone());
                UI.with(|u| *u.borrow_mut() = Some(ui.clone()));
                ui.start_call(&options, sink, signal, restricted);
                ui.window.present();
                ui.first_time();
            }
            Err(e) => {
                let what = gettext("Amsel cannot reach PipeWire, which carries the sound.");
                let said = e.to_string();
                tracing::error!(target: "amsel::window", error = said.as_str(), "pipewire.failed");
                complain(&what, &said);
                failing.set(true);
                error_window(app, &what).present();
            }
        }
    });
    app.run_with_args::<&str>(&[]);
    // The sound thread ends with the last handle.
    UI.with(|ui| ui.borrow_mut().take());
    match (signal.load(Relaxed), failed.get()) {
        (0, false) => ExitCode::SUCCESS,
        (0, true) => ExitCode::FAILURE,
        (n, _) => ExitCode::from(128 + n as u8),
    }
}

fn style() {
    let Some(display) = gdk::Display::default() else { return };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(STYLE);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    follow_theme(&display);
}

/// Light or dark and the colours, as the desktop says. Without the session bus GTK only reads its
/// files at the start, so they are read again when KDE changes them.
fn follow_theme(display: &gdk::Display) {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    let Some(directory) = config.map(|c| c.join("gtk-4.0")) else { return };
    let [settings_ini, own_css, colours_css] =
        ["settings.ini", "gtk.css", "colors.css"].map(|name| directory.join(name));
    let apply = |file: &PathBuf| {
        let keys = glib::KeyFile::new();
        let Some(settings) = gtk::Settings::default() else { return };
        if keys.load_from_file(file, glib::KeyFileFlags::NONE).is_err() {
            return;
        }
        let dark = keys.boolean("Settings", "gtk-application-prefer-dark-theme").unwrap_or(false);
        settings.set_gtk_application_prefer_dark_theme(dark);
        if let Ok(theme) = keys.string("Settings", "gtk-theme-name") {
            settings.set_gtk_theme_name(Some(&theme));
        }
    };
    apply(&settings_ini);
    // Lies over what GTK read at the start, and stays empty until a file changes.
    let colours = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(display, &colours, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
    let changed = |file: &PathBuf| std::fs::metadata(file).and_then(|m| m.modified()).ok();
    // KDE writes its colours into colors.css, which gtk.css imports.
    let looks = move |files: [&PathBuf; 3]| files.map(changed);
    let mut seen = looks([&settings_ini, &own_css, &colours_css]);
    glib::timeout_add_local(Duration::from_secs(3), move || {
        let now = looks([&settings_ini, &own_css, &colours_css]);
        if now != seen {
            apply(&settings_ini);
            if now[1..] != seen[1..] {
                match own_css.exists() {
                    true => colours.load_from_path(&own_css),
                    false => colours.load_from_string(""),
                }
            }
            seen = now;
        }
        glib::ControlFlow::Continue
    });
}

// Small builders, so that the views read as what they show.

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn row(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

fn text(content: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(content));
    label.set_wrap(true);
    label.set_justify(gtk::Justification::Center);
    label.set_max_width_chars(56);
    label
}

fn classed<W: IsA<gtk::Widget>>(widget: W, class: &str) -> W {
    widget.add_css_class(class);
    widget
}

fn centred<W: IsA<gtk::Widget>>(widget: W) -> W {
    widget.set_halign(gtk::Align::Center);
    widget.set_valign(gtk::Align::Center);
    widget
}

fn margins(widget: &impl IsA<gtk::Widget>, margin: i32) {
    widget.set_margin_top(margin);
    widget.set_margin_bottom(margin);
    widget.set_margin_start(margin);
    widget.set_margin_end(margin);
}

fn page(spacing: i32) -> gtk::Box {
    let page = centred(column(spacing));
    margins(&page, 20);
    page
}

/// Text over the picture, in the middle of one edge.
fn badge_at(content: &str, valign: gtk::Align, margin: i32) -> gtk::Label {
    let label = classed(text(content), "badge");
    label.set_halign(gtk::Align::Center);
    label.set_valign(valign);
    label.set_margin_top(margin);
    label.set_margin_bottom(margin);
    label.set_visible(false);
    label
}

/// An icon drawn in the colour of the text around it.
struct Icon {
    area: gtk::DrawingArea,
    data: Rc<Cell<&'static str>>,
}

impl Icon {
    fn new(data: &'static str, size: i32) -> Self {
        let area = centred(gtk::DrawingArea::new());
        area.set_content_width(size);
        area.set_content_height(size);
        let data = Rc::new(Cell::new(data));
        let drawn = data.clone();
        area.set_draw_func(move |area, cr, width, height| {
            draw_icon(area, cr, drawn.get(), width.min(height))
        });
        Icon { area, data }
    }

    fn set(&self, data: &'static str) {
        self.data.set(data);
        self.area.queue_draw();
    }
}

fn draw_icon(area: &gtk::DrawingArea, cr: &cairo::Context, data: &str, size: i32) {
    let Ok(path) = gsk::Path::parse(data) else { return };
    let colour = area.color();
    cr.scale(f64::from(size) / 960.0, f64::from(size) / 960.0);
    cr.translate(0.0, 960.0);
    path.to_cairo(cr);
    cr.set_source_rgba(
        colour.red().into(),
        colour.green().into(),
        colour.blue().into(),
        colour.alpha().into(),
    );
    let _ = cr.fill();
}

/// A round button with a word below.
struct Round<B> {
    whole: gtk::Box,
    button: B,
    icon: Icon,
    word: gtk::Label,
}

fn round<B: IsA<gtk::Widget>>(button: B, icon: Icon, word: &str) -> Round<B> {
    button.add_css_class("round");
    button.set_halign(gtk::Align::Center);
    let word = classed(gtk::Label::new(Some(word)), "under");
    let whole = column(6);
    whole.append(&button);
    whole.append(&word);
    whole.set_size_request(84, -1);
    Round { whole, button, icon, word }
}

fn push_button(data: &'static str, word: &str) -> Round<gtk::Button> {
    let (button, icon) = (gtk::Button::new(), Icon::new(data, 28));
    button.set_child(Some(&icon.area));
    round(button, icon, word)
}

impl Round<gtk::Button> {
    /// Off is told three ways: colour, a crossed icon and the word.
    fn show(&self, on: bool, icon: &'static str, word: &str, tip: &str) {
        self.icon.set(icon);
        self.word.set_text(word);
        self.button.set_tooltip_text(Some(tip));
        match on {
            true => self.button.remove_css_class("off"),
            false => self.button.add_css_class("off"),
        }
    }
}

/// What the person can switch, and where the window stands.
struct State {
    microphone: bool,
    camera: bool,
    /// Index into the cameras.
    chosen: usize,
    url: String,
    code: String,
    accepted: Option<Instant>,
    ringing: bool,
    picture: bool,
    moved: Instant,
    pointer: (f64, f64),
    always: bool,
    /// Of the own picture: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
    corner: usize,
    /// The own picture is the large one.
    swapped: bool,
    /// Whether the digits of this call were compared.
    checked: bool,
    hint: bool,
    over_controls: bool,
    inhibited: u32,
    step: usize,
    closing: bool,
    finished: bool,
    menu_devices: (Vec<Device>, Vec<Device>),
}

struct Ui {
    app: gtk::Application,
    window: gtk::ApplicationWindow,
    stack: gtk::Stack,
    post: RefCell<Option<Commands>>,
    sound: Arc<Sound>,
    cameras: Vec<Camera>,
    /// Whether there is a picture to switch on: a camera found, or one named on the command line.
    offers_camera: bool,
    state: RefCell<State>,
    failed: Rc<Cell<bool>>,
    // Waiting.
    link: gtk::Label,
    copy: gtk::Button,
    // Ringing.
    ring_code: gtk::Label,
    ring_own: gtk::Overlay,
    ring_controls: gtk::Box,
    // In the call.
    call: gtk::Overlay,
    backdrop: gtk::Picture,
    video: gdk::Paintable,
    waiting: gtk::Label,
    chrome: [gtk::Revealer; 3],
    call_controls: gtk::Box,
    duration: gtk::Label,
    badge: gtk::Box,
    muted: gtk::Label,
    sign: gtk::Box,
    banner: gtk::Label,
    toast: gtk::Label,
    own_slot: gtk::Box,
    shown: gtk::Picture,
    lock: gtk::Button,
    check_word: gtk::Label,
    peek: gtk::Label,
    /// Says that the camera has too little light.
    dim_light: gtk::Label,
    sheet: Sheet,
    // The own picture and the buttons move between ringing and the call.
    own: gtk::Overlay,
    own_picture: gtk::Picture,
    own_off: gtk::Label,
    controls: gtk::Box,
    microphone: Round<gtk::Button>,
    camera: Round<gtk::Button>,
    more: Round<gtk::MenuButton>,
    // Under “More”.
    menu_code: gtk::Label,
    menu_camera: gtk::DropDown,
    menu_microphone: gtk::DropDown,
    menu_speaker: gtk::DropDown,
    menu_always: gtk::CheckButton,
    menu_hint: gtk::CheckButton,
    menu_noise: gtk::CheckButton,
    /// Set while the lists are filled, which selects too.
    filling: Cell<bool>,
    // Ended and failed.
    ended_reason: gtk::Label,
    ended_time: gtk::Label,
    error_text: gtk::Label,
    // The introduction.
    dim: gtk::DrawingArea,
    card: gtk::Box,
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
    };
    tracing::info!(target: "amsel::window", reason = name, on, device, "command");
}

fn state_file(name: &str) -> Option<PathBuf> {
    sandbox::state_dir().map(|d| d.join(name))
}

/// A list to choose a device from.
fn chooser() -> gtk::DropDown {
    let list = gtk::DropDown::from_strings(&[]);
    list.set_hexpand(true);
    list
}

fn fill_list(list: &gtk::DropDown, names: &[&str], selected: usize) {
    list.set_model(Some(&gtk::StringList::new(names)));
    list.set_selected(selected as u32);
}

fn minutes(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// The link without its secret part, which nobody reads and a screenshot would carry away.
fn shown(url: &str) -> String {
    match url.split_once('#') {
        Some((page, _)) => format!("{page}#…"),
        None => url.to_string(),
    }
}

/// Six digits read more easily in two halves.
fn halves(code: &str) -> String {
    match code.len() {
        6 => format!("{} {}", &code[..3], &code[3..]),
        _ => code.to_string(),
    }
}

fn error_window(app: &gtk::Application, what: &str) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder().application(app).title("Amsel").default_width(560).build();
    let content = page(20);
    content.append(&classed(text(&gettext("That did not work")), "title"));
    let message = text(what);
    message.set_selectable(true);
    // Selectable with the mouse, without coming up already marked.
    message.set_focusable(false);
    content.append(&message);
    let close = centred(gtk::Button::with_label(&gettext("Close")));
    let closed = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = closed.upgrade() {
            window.close();
        }
    });
    content.append(&close);
    window.set_child(Some(&content));
    window
}

/// The views of the window and the parts of them which change.
impl Ui {
    fn new(
        app: &gtk::Application,
        options: &Options,
        sink: &gst::Element,
        cameras: Vec<Camera>,
        sound: Arc<Sound>,
        failed: Rc<Cell<bool>>,
    ) -> Rc<Ui> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Amsel")
            .default_width(960)
            .default_height(640)
            .build();
        let stack = gtk::Stack::new();
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);

        // Waiting for the guest.
        let wait = page(20);
        wait.append(&classed(text(&gettext("Waiting for your guest")), "title"));
        wait.append(&text(&gettext(
            "Send this link to one person. It is valid for 60 minutes and for one call.",
        )));
        let link = gtk::Label::new(Some("…"));
        link.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        link.set_max_width_chars(56);
        wait.append(&link);
        let copy = classed(gtk::Button::with_label(&gettext("Copy link")), "suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancel"));
        cancel.set_tooltip_text(Some(&gettext("End without a call (Ctrl+W)")));
        let buttons = centred(row(20));
        buttons.append(&copy);
        buttons.append(&cancel);
        wait.append(&buttons);
        stack.add_named(&wait, Some("wait"));

        // Someone is there.
        let ring = page(8);
        ring.append(&classed(text(&gettext("Accept the call?")), "title"));
        ring.append(&text(&gettext(
            "Someone opened your link. Until you accept, they see and hear nothing.",
        )));
        let own_picture = gtk::Picture::new();
        own_picture.set_content_fit(gtk::ContentFit::Contain);
        own_picture.set_can_shrink(true);
        let own_off = classed(gtk::Label::new(Some(&gettext("Camera off"))), "over");
        own_off.set_visible(false);
        let own = classed(gtk::Overlay::new(), "own");
        own.set_overflow(gtk::Overflow::Hidden);
        own.set_child(Some(&own_picture));
        own.add_overlay(&own_off);
        let ring_own = centred(gtk::Overlay::new());
        ring_own.set_size_request(384, 216);
        ring_own.set_margin_top(12);
        ring.append(&ring_own);
        let ring_code = text("");
        ring.append(&ring_code);
        let ring_controls = centred(row(0));
        ring_controls.set_margin_top(8);
        ring.append(&ring_controls);
        let accept = classed(gtk::Button::with_label(&gettext("Accept")), "suggested-action");
        accept.set_tooltip_text(Some(&gettext("Picture and sound go out from now on (Ctrl+Enter)")));
        let decline = classed(gtk::Button::with_label(&gettext("Decline")), "destructive-action");
        decline.set_tooltip_text(Some(&gettext("Send the guest away (Ctrl+W)")));
        let answers = centred(row(40));
        answers.set_margin_top(16);
        answers.append(&accept);
        answers.append(&decline);
        ring.append(&answers);
        let hint = classed(text(&gettext("Point at a button and it explains itself.")), "dim-label");
        hint.set_margin_top(8);
        ring.append(&hint);
        stack.add_named(&ring, Some("ring"));

        // The call.
        let video = sink.property::<gdk::Paintable>("paintable");
        let call = classed(gtk::Overlay::new(), "call");
        let backdrop = gtk::Picture::new();
        backdrop.set_content_fit(gtk::ContentFit::Cover);
        backdrop.set_can_shrink(true);
        call.set_child(Some(&backdrop));
        call.add_overlay(&classed(row(0), "dim"));
        let shown = gtk::Picture::for_paintable(&video);
        shown.set_content_fit(gtk::ContentFit::Contain);
        shown.set_can_shrink(true);
        call.add_overlay(&gtk::GraphicsOffload::new(Some(&shown)));
        let waiting = centred(classed(text(&gettext("Waiting for the picture…")), "badge"));
        call.add_overlay(&waiting);

        let shade = classed(row(0), "shade");
        shade.set_valign(gtk::Align::End);
        let badge = classed(row(8), "badge");
        badge.set_halign(gtk::Align::Start);
        badge.set_valign(gtk::Align::Start);
        // The word stands there until the digits were compared once.
        let lock = classed(gtk::Button::new(), "flat");
        lock.add_css_class("lock");
        let inside = row(6);
        inside.append(&Icon::new(icons::LOCK, 18).area);
        let check_word = gtk::Label::new(Some(&gettext("Check")));
        inside.append(&check_word);
        lock.set_child(Some(&inside));
        lock.set_tooltip_text(Some(&gettext("Compare the check code (F2)")));
        badge.append(&lock);
        let duration = gtk::Label::new(Some("00:00"));
        badge.append(&duration);
        let call_controls = centred(row(18));
        call_controls.set_valign(gtk::Align::End);
        call_controls.set_margin_bottom(20);
        let chrome = [shade.upcast::<gtk::Widget>(), badge.clone().upcast(), call_controls.clone().upcast()]
            .map(|child| {
                let revealer = gtk::Revealer::new();
                revealer.set_transition_type(gtk::RevealerTransitionType::Crossfade);
                revealer.set_transition_duration(200);
                revealer.set_reveal_child(true);
                revealer.set_halign(child.halign());
                revealer.set_valign(child.valign());
                revealer.set_child(Some(&child));
                call.add_overlay(&revealer);
                revealer
            });
        chrome[0].set_halign(gtk::Align::Fill);
        chrome[0].set_can_target(false);
        chrome[1].set_margin_top(12);
        chrome[1].set_margin_start(12);

        let own_slot = column(0);
        margins(&own_slot, 20);
        call.add_overlay(&own_slot);

        let muted = badge_at(&gettext("Your microphone is off."), gtk::Align::End, 130);
        call.add_overlay(&muted);
        let sign = classed(row(0), "sign");
        sign.append(&Icon::new(icons::MIC_OFF, 24).area);
        sign.set_halign(gtk::Align::Start);
        sign.set_valign(gtk::Align::End);
        margins(&sign, 20);
        sign.set_tooltip_text(Some(&gettext("Your microphone is off.")));
        sign.set_visible(false);
        call.add_overlay(&sign);
        let banner = badge_at(
            &gettext("The connection is interrupted. Waiting up to 30 seconds for your guest."),
            gtk::Align::Start,
            64,
        );
        call.add_overlay(&banner);
        let toast = badge_at("", gtk::Align::Start, 12);
        call.add_overlay(&toast);
        let little = gettext("Little light. With more light your picture gets better.");
        let dim_light = badge_at(&little, gtk::Align::Start, 108);
        dim_light.set_visible(false);
        call.add_overlay(&dim_light);
        let peek = badge_at(&gettext("Move the pointer for the buttons"), gtk::Align::Start, 12);
        peek.set_can_target(false);
        peek.set_visible(false);
        call.add_overlay(&peek);
        stack.add_named(&call, Some("call"));

        // The end.
        let ended = page(20);
        ended.append(&classed(text(&gettext("Call ended")), "title"));
        let ended_reason = text("");
        let ended_time = text("");
        ended.append(&ended_reason);
        ended.append(&ended_time);
        let close = centred(gtk::Button::with_label(&gettext("Close")));
        ended.append(&close);
        stack.add_named(&ended, Some("ended"));

        let failure = page(20);
        failure.append(&classed(text(&gettext("That did not work")), "title"));
        let error_text = text("");
        error_text.set_selectable(true);
        error_text.set_focusable(false);
        failure.append(&error_text);
        let close_error = centred(gtk::Button::with_label(&gettext("Close")));
        failure.append(&close_error);
        stack.add_named(&failure, Some("error"));

        // The buttons of ringing and call.
        let controls = row(18);
        let microphone = push_button(icons::MIC, &gettext("Microphone"));
        let camera = push_button(icons::VIDEOCAM, &gettext("Camera"));
        let more_button = gtk::MenuButton::new();
        let more_icon = Icon::new(icons::MORE_HORIZ, 28);
        more_button.set_child(Some(&more_icon.area));
        more_button.set_direction(gtk::ArrowType::Up);
        let more = round(more_button, more_icon, &gettext("More"));
        more.button.set_tooltip_text(Some(&gettext("Devices, check code and full screen (F10)")));
        controls.append(&microphone.whole);
        controls.append(&camera.whole);
        controls.append(&more.whole);

        let menu = column(8);
        margins(&menu, 12);
        menu.set_size_request(360, -1);
        let menu_code = gtk::Label::new(None);
        menu_code.set_xalign(0.0);
        let menu_camera = chooser();
        // Before the menu is ever shown: a list which goes insensitive while the menu opens takes
        // the keyboard with it, and Tab then walks the buttons behind the menu.
        menu_camera.set_sensitive(!cameras.is_empty());
        let menu_microphone = chooser();
        let menu_speaker = chooser();
        let lists = gtk::Grid::new();
        lists.set_row_spacing(8);
        lists.set_column_spacing(12);
        let rows: [(String, &gtk::Widget); 4] = [
            (gettext("Check code"), menu_code.upcast_ref()),
            (gettext("Camera"), menu_camera.upcast_ref()),
            (gettext("Microphone"), menu_microphone.upcast_ref()),
            (gettext("Speaker"), menu_speaker.upcast_ref()),
        ];
        for (at, (name, widget)) in (0..).zip(rows) {
            let label = gtk::Label::new(Some(&name));
            label.set_xalign(1.0);
            lists.attach(&label, 0, at, 1, 1);
            lists.attach(widget, 1, at, 1, 1);
        }
        menu.append(&lists);
        let menu_noise = gtk::CheckButton::with_label(&gettext("Remove background noise"));
        menu_noise.set_widget_name("noise");
        menu.append(&menu_noise);
        let menu_always = gtk::CheckButton::with_label(&gettext("Always show the buttons"));
        menu.append(&menu_always);
        let menu_hint = gtk::CheckButton::with_label(&gettext("Show a hint when the buttons go"));
        menu.append(&menu_hint);
        let help = gtk::Button::with_label(&gettext("Help (H)"));
        menu.append(&help);
        let fullscreen = gtk::Button::with_label(&gettext("Full screen (F11)"));
        let introduce = gtk::Button::with_label(&gettext("Introduction (F1)"));
        menu.append(&fullscreen);
        menu.append(&introduce);
        let popover = gtk::Popover::new();
        popover.set_child(Some(&menu));
        more.button.set_popover(Some(&popover));

        // The introduction lies over everything.
        let tour = gtk::Overlay::new();
        tour.set_child(Some(&stack));
        let dim = gtk::DrawingArea::new();
        dim.set_visible(false);
        tour.add_overlay(&dim);
        let card = classed(column(8), "card");
        card.set_halign(gtk::Align::Center);
        card.set_valign(gtk::Align::End);
        card.set_margin_bottom(40);
        card.set_size_request(380, -1);
        card.set_visible(false);
        tour.add_overlay(&card);
        let sheet = Sheet::new();
        tour.add_overlay(&sheet.card);
        window.set_child(Some(&tour));

        let always = state_file("always-show").is_some_and(|f| f.exists());
        menu_always.set_active(always);
        let hint = !state_file("no-hint").is_some_and(|f| f.exists());
        menu_hint.set_active(hint);
        // On unless the person switched it off; the file marks that.
        menu_noise.set_active(!state_file("keep-noise").is_some_and(|f| f.exists()));
        let chosen = options
            .camera
            .as_deref()
            .and_then(|device| cameras.iter().position(|c| c.device == device))
            .unwrap_or(0);
        let offers_camera = options.camera.is_some() || !cameras.is_empty();
        let state = State {
            microphone: true,
            camera: offers_camera,
            chosen,
            url: String::new(),
            code: String::new(),
            accepted: None,
            ringing: false,
            picture: false,
            moved: Instant::now(),
            pointer: (-1.0, -1.0),
            always,
            corner: 3,
            swapped: false,
            checked: false,
            hint,
            over_controls: false,
            inhibited: 0,
            step: 0,
            closing: false,
            finished: false,
            menu_devices: Default::default(),
        };
        let ui = Rc::new(Ui {
            app: app.clone(),
            window,
            stack,
            post: RefCell::new(None),
            sound,
            cameras,
            offers_camera,
            state: RefCell::new(state),
            failed,
            link,
            copy,
            ring_code,
            ring_own,
            ring_controls,
            call,
            backdrop,
            video,
            waiting,
            chrome,
            call_controls,
            duration,
            badge,
            muted,
            sign,
            banner,
            toast,
            own_slot,
            shown,
            lock,
            check_word,
            peek,
            dim_light,
            sheet,
            own,
            own_picture,
            own_off,
            controls,
            microphone,
            camera,
            more,
            menu_code,
            menu_camera,
            menu_microphone,
            menu_speaker,
            menu_always,
            menu_hint,
            menu_noise,
            filling: Cell::new(false),
            ended_reason,
            ended_time,
            error_text,
            dim,
            card,
        });
        ui.connect_buttons([&cancel, &accept, &decline, &close, &close_error, &fullscreen, &introduce]);
        ui.connect_menu();
        ui.connect_sheet(&help);
        ui.connect_input();
        if options.json && options.stats {
            ui.report_focus(options.printer());
        }
        ui.move_controls(false);
        ui.place_own();
        ui.show_toggles();
        ui
    }

    /// Calls `act` when the button is pressed.
    fn on(self: &Rc<Self>, button: &gtk::Button, act: fn(&Rc<Ui>)) {
        let ui = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                act(&ui);
            }
        });
    }

    fn connect_buttons(self: &Rc<Self>, buttons: [&gtk::Button; 7]) {
        let [cancel, accept, decline, close, close_error, fullscreen, introduce] = buttons;
        self.on(cancel, |ui| ui.leave());
        self.on(decline, |ui| ui.send(Command::HangUp));
        self.on(accept, |ui| ui.accept());
        self.on(close, |ui| ui.window.close());
        self.on(close_error, |ui| ui.window.close());
        self.on(&self.copy, |ui| ui.copy_link());
        self.on(&self.microphone.button, |ui| ui.toggle_microphone());
        self.on(&self.camera.button, |ui| ui.toggle_camera());
        self.on(fullscreen, |ui| {
            ui.more.button.popdown();
            ui.toggle_fullscreen();
        });
        self.on(introduce, |ui| {
            ui.more.button.popdown();
            ui.show_step(1);
        });

        let hang = push_button(icons::CALL_END, &gettext("Hang up"));
        hang.button.add_css_class("hangup");
        hang.button.set_tooltip_text(Some(&gettext("End the call (Ctrl+W)")));
        // Away from the others, so that it is not hit by mistake.
        hang.whole.set_margin_start(32);
        self.on(&hang.button, |ui| ui.leave());
        self.call_controls.append(&hang.whole);
    }

    fn connect_menu(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.menu_noise.connect_toggled(move |check| {
            let Some(ui) = ui.upgrade() else { return };
            if let Some(file) = state_file("keep-noise") {
                let _ = match check.is_active() {
                    true => std::fs::remove_file(file),
                    false => std::fs::write(file, b""),
                };
            }
            ui.send(Command::RemoveNoise(check.is_active()));
        });
        let ui = Rc::downgrade(self);
        self.menu_always.connect_toggled(move |check| {
            let Some(ui) = ui.upgrade() else { return };
            ui.state.borrow_mut().always = check.is_active();
            if let Some(file) = state_file("always-show") {
                let _ = match check.is_active() {
                    true => std::fs::write(file, b""),
                    false => std::fs::remove_file(file),
                };
            }
            ui.wake();
        });
        if let Some(popover) = self.more.button.popover() {
            let ui = Rc::downgrade(self);
            popover.connect_show(move |_| {
                if let Some(ui) = ui.upgrade() {
                    ui.fill_menu();
                }
            });
        }
        let ui = Rc::downgrade(self);
        self.menu_camera.connect_selected_notify(move |list| {
            let Some(ui) = ui.upgrade() else { return };
            let at = list.selected() as usize;
            let Some(camera) = ui.cameras.get(at) else { return };
            if !ui.filling.get() && ui.state.borrow().chosen != at {
                ui.state.borrow_mut().chosen = at;
                ui.send(Command::ChooseCamera(camera.device.clone()));
            }
        });
        for speaker in [false, true] {
            let list = if speaker { &self.menu_speaker } else { &self.menu_microphone };
            let ui = Rc::downgrade(self);
            list.connect_selected_notify(move |list| {
                let Some(ui) = ui.upgrade() else { return };
                if ui.filling.get() {
                    return;
                }
                let node = {
                    let state = ui.state.borrow();
                    let devices = if speaker { &state.menu_devices.1 } else { &state.menu_devices.0 };
                    let at = (list.selected() as usize).checked_sub(1);
                    at.and_then(|at| devices.get(at)).map(|d| d.node.clone())
                };
                ui.send(match speaker {
                    true => Command::ChooseSpeaker(node),
                    false => Command::ChooseMicrophone(node),
                });
            });
        }
    }

    /// The check code at the lock, the help under “More” and the switch for the hint.
    fn connect_sheet(self: &Rc<Self>, help: &gtk::Button) {
        self.on(&self.lock, |ui| ui.sheet.show(true));
        self.on(help, |ui| {
            ui.more.button.popdown();
            ui.sheet.show(false);
        });
        self.on(&self.sheet.close, |ui| ui.sheet.hide());
        self.on(&self.sheet.checked, |ui| {
            ui.state.borrow_mut().checked = true;
            ui.check_word.set_visible(false);
            ui.sheet.hide();
        });
        let ui = Rc::downgrade(self);
        self.menu_hint.connect_toggled(move |check| {
            let Some(ui) = ui.upgrade() else { return };
            ui.state.borrow_mut().hint = check.is_active();
            if let Some(file) = state_file("no-hint") {
                let _ = match check.is_active() {
                    true => std::fs::remove_file(file),
                    false => std::fs::write(file, b""),
                };
            }
        });
    }

    /// With `--json --stats`: says where the keyboard is each time it moves.
    fn report_focus(&self, printer: Printer) {
        let Some(popover) = self.more.button.popover() else { return };
        self.window.connect_focus_widget_notify(move |window| {
            let focus = gtk::prelude::GtkWindowExt::focus(window);
            let menu = focus.as_ref().is_some_and(|w| w.is_ancestor(&popover));
            let widget = focus.map(|w| w.widget_name().to_string());
            printer.event_json(
                serde_json::json!({"event": "focus", "menu": menu, "widget": widget}).to_string(),
            );
        });
    }

    fn connect_input(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| match ui.upgrade() {
            Some(ui) => ui.key(key, modifiers),
            None => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);

        let motion = gtk::EventControllerMotion::new();
        let ui = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            let Some(ui) = ui.upgrade() else { return };
            // Widgets appearing under a resting pointer report a motion too.
            let before = std::mem::replace(&mut ui.state.borrow_mut().pointer, (x, y));
            if (before.0 - x).abs() + (before.1 - y).abs() > 1.0 {
                ui.wake();
            }
        });
        self.window.add_controller(motion);
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = Rc::downgrade(self);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(ui) = ui.upgrade() {
                ui.wake();
            }
        });
        self.window.add_controller(click);

        let over = gtk::EventControllerMotion::new();
        let ui = Rc::downgrade(self);
        over.connect_contains_pointer_notify(move |motion| {
            if let Some(ui) = ui.upgrade() {
                ui.state.borrow_mut().over_controls = motion.contains_pointer();
            }
        });
        self.call_controls.add_controller(over);

        // The own picture can be taken to another corner.
        let drag = gtk::GestureDrag::new();
        let ui = Rc::downgrade(self);
        drag.connect_drag_end(move |drag, dx, dy| {
            let Some(ui) = ui.upgrade() else { return };
            let Some((x, y)) = drag.start_point() else { return };
            if dx.hypot(dy) < 8.0 {
                ui.swap();
                return;
            }
            let dropped = graphene::Point::new((x + dx) as f32, (y + dy) as f32);
            if let Some(end) = ui.own_slot.compute_point(&ui.call, &dropped) {
                let right = f64::from(end.x()) > f64::from(ui.call.width()) / 2.0;
                let bottom = f64::from(end.y()) > f64::from(ui.call.height()) / 2.0;
                ui.state.borrow_mut().corner = usize::from(right) + 2 * usize::from(bottom);
                ui.place_own();
            }
        });
        self.own_slot.add_controller(drag);
        let tip = gettext("Click to exchange the two pictures (V), drag to move (P)");
        self.own_slot.set_tooltip_text(Some(&tip));

        let ui = Rc::downgrade(self);
        self.window.connect_close_request(move |window| match ui.upgrade() {
            Some(ui) if !ui.state.borrow().finished => {
                // The call ends first; the window goes when it is done.
                ui.state.borrow_mut().closing = true;
                ui.send(Command::HangUp);
                window.set_visible(false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });

        let ui = Rc::downgrade(self);
        self.dim.set_draw_func(move |area, cr, width, height| {
            if let Some(ui) = ui.upgrade() {
                ui.draw_dim(area, cr, width, height);
            }
        });

        self.every(Duration::from_millis(250), |ui| ui.tick());
        self.every(Duration::from_secs(1), |ui| ui.paint_backdrop());
    }

    fn every(self: &Rc<Self>, pause: Duration, act: fn(&Ui)) {
        let ui = Rc::downgrade(self);
        glib::timeout_add_local(pause, move || match ui.upgrade() {
            Some(ui) => {
                act(&ui);
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }
}

/// What happens in the window.
impl Ui {
    fn start_call(
        &self,
        options: &Options,
        sink: gst::Element,
        signal: Arc<AtomicUsize>,
        restricted: &'static str,
    ) {
        let (post, inbox) = match mailbox::<Message>() {
            Ok(mail) => mail,
            Err(e) => return self.finish(Err(e.to_string())),
        };
        *self.post.borrow_mut() = Some(post.clone());
        let source = match options.camera.as_deref() {
            Some(TEST) => Source::Test,
            Some(device) => Source::Camera(device.into()),
            None => match self.cameras.first() {
                Some(camera) => Source::Camera(camera.device.clone()),
                None => Source::Black,
            },
        };
        let mut settings = options.settings(source, true);
        settings.remove_noise = self.menu_noise.is_active();
        let mut relay = Relay(options.printer());
        // One own picture at a time on its way to the window; more would only queue up.
        let busy = Arc::new(AtomicBool::new(false));
        let show = move |own: Own| {
            if !busy.swap(true, Relaxed) {
                let busy = busy.clone();
                in_window(move |ui| {
                    busy.store(false, Relaxed);
                    ui.show_own(own);
                });
            }
        };
        let desktop = Desktop {
            software: options.software,
            picture: Some(sink),
            own: Some(Arc::new(show)),
            audio: Some(self.sound.clone()),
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
            tell(Notice::Finished(ended));
        });
        if let Err(e) = thread {
            self.finish(Err(e.to_string()));
        }
    }

    fn send(&self, command: Command) {
        record(&command);
        if let Some(post) = &*self.post.borrow() {
            post.send(Message::Command(command));
        }
    }

    /// Hang up, or close the window if there is no call to end.
    fn leave(&self) {
        let nothing = {
            let state = self.state.borrow();
            state.finished || (state.accepted.is_none() && !state.ringing)
        };
        match nothing {
            true => self.window.close(),
            false => self.send(Command::HangUp),
        }
    }

    fn accept(&self) {
        if self.state.borrow().ringing {
            self.send(Command::Accept);
        }
    }

    fn copy_link(&self) {
        let url = self.state.borrow().url.clone();
        if url.is_empty() {
            return;
        }
        self.copy.clipboard().set_text(&url);
        self.copy.set_label(&gettext("Copied"));
        let copy = self.copy.clone();
        glib::timeout_add_local_once(Duration::from_secs(2), move || copy.set_label(&gettext("Copy link")));
    }

    fn toggle_microphone(&self) {
        let on = {
            let mut state = self.state.borrow_mut();
            state.microphone = !state.microphone;
            state.microphone
        };
        self.send(Command::Microphone(on));
        self.show_toggles();
    }

    fn toggle_camera(&self) {
        if !self.camera.button.is_sensitive() {
            return;
        }
        let on = {
            let mut state = self.state.borrow_mut();
            state.camera = !state.camera;
            state.camera
        };
        self.send(Command::Camera(on));
        self.show_toggles();
    }

    fn show_toggles(&self) {
        let (microphone, camera) = {
            let state = self.state.borrow();
            (state.microphone, state.camera)
        };
        match microphone {
            true => self.microphone.show(
                true,
                icons::MIC,
                &gettext("Microphone"),
                &gettext("Turn your microphone off (M)"),
            ),
            false => self.microphone.show(
                false,
                icons::MIC_OFF,
                &gettext("Muted"),
                &gettext("Turn your microphone on (M)"),
            ),
        }
        match camera {
            true => self.camera.show(
                true,
                icons::VIDEOCAM,
                &gettext("Camera"),
                &gettext("Turn your camera off (C)"),
            ),
            false => self.camera.show(
                false,
                icons::VIDEOCAM_OFF,
                &gettext("Camera off"),
                &gettext("Turn your camera on (C)"),
            ),
        }
        if !self.offers_camera {
            self.camera.button.set_sensitive(false);
            self.camera.whole.set_tooltip_text(Some(&gettext("No camera was found.")));
        }
        if !camera && self.state.borrow().swapped {
            self.swap();
        }
        self.own_off.set_visible(!camera);
        if !camera {
            self.dim_light.set_visible(false);
            self.own_picture.set_paintable(gdk::Paintable::NONE);
        }
        self.wake();
    }

    fn show_own(&self, own: Own) {
        if !self.state.borrow().camera {
            return;
        }
        self.dim_light.set_visible(own.dim && self.state.borrow().accepted.is_some());
        let stride = own.width as usize * 4;
        let bytes = glib::Bytes::from_owned(own.rgba);
        let format = gdk::MemoryFormat::R8g8b8a8;
        let texture = gdk::MemoryTexture::new(own.width, own.height, format, &bytes, stride);
        let own = match self.state.borrow().swapped {
            true => &self.shown,
            false => &self.own_picture,
        };
        own.set_paintable(Some(&texture));
    }

    /// Puts the own picture into its corner.
    fn place_own(&self) {
        let corner = self.state.borrow().corner;
        let side = |second| if second { gtk::Align::End } else { gtk::Align::Start };
        self.own_slot.set_halign(side(corner % 2 == 1));
        self.own_slot.set_valign(side(corner >= 2));
        self.raise_own();
    }

    /// The own picture keeps clear of the buttons while they are there.
    fn raise_own(&self) {
        let bottom = self.state.borrow().corner >= 2;
        // Beside the buttons on a wide window, above them on a narrow one.
        let narrow = self.call.width() < 1100;
        let shown = self.chrome[2].reveals_child();
        self.own_slot.set_margin_bottom(if bottom && shown && narrow { 130 } else { 20 });
    }

    /// Exchanges the small and the large picture, in a running call only.
    fn swap(&self) {
        let swapped = {
            let mut state = self.state.borrow_mut();
            if state.accepted.is_none() || (!state.camera && !state.swapped) {
                return;
            }
            state.swapped = !state.swapped;
            state.swapped
        };
        let (large, small) = (self.shown.paintable(), self.own_picture.paintable());
        self.shown.set_paintable(small.as_ref());
        self.own_picture.set_paintable(large.as_ref());
        self.backdrop.set_visible(!swapped);
    }

    /// The buttons come back and stay for a while.
    fn wake(&self) {
        self.peek.set_visible(false);
        self.state.borrow_mut().moved = Instant::now();
        self.reveal(true);
    }

    fn reveal(&self, shown: bool) {
        if self.chrome[2].reveals_child() != shown {
            for part in &self.chrome {
                part.set_reveal_child(shown);
            }
            self.call.set_cursor_from_name(if shown { None } else { Some("none") });
        }
        let muted = !self.state.borrow().microphone;
        self.muted.set_visible(muted && shown);
        self.sign.set_visible(muted && !shown);
        self.raise_own();
    }

    fn tick(&self) {
        let (accepted, hide, hint) = {
            let state = self.state.borrow();
            // The buttons stay while there is nothing else to see or while they are in use.
            let busy = state.always
                || !state.picture
                || state.over_controls
                || state.step > 0
                || self.sheet.card.is_visible()
                || (self.window.gets_focus_visible() && self.lock.has_focus())
                || self.more.button.is_active()
                || (self.window.gets_focus_visible() && self.call_controls.focus_child().is_some());
            let idle = state.moved.elapsed();
            let hide = !busy && idle >= HIDE_AFTER;
            (state.accepted, hide, hide && state.hint && idle < HIDE_AFTER + PEEK)
        };
        let Some(accepted) = accepted else { return };
        self.duration.set_text(&minutes(accepted.elapsed().as_secs()));
        self.reveal(!hide);
        self.peek.set_visible(hint);
    }

    /// The bars beside the picture are filled with the same picture, blurred and dark. It is made
    /// small and once a second, which costs next to nothing; stretched it is soft by itself.
    fn paint_backdrop(&self) {
        if !self.state.borrow().picture || !self.window.is_visible() {
            return;
        }
        let aspect = self.video.intrinsic_aspect_ratio();
        if aspect <= 0.0 {
            return;
        }
        let (width, height) = if aspect >= 1.0 { (96.0, 96.0 / aspect) } else { (96.0 * aspect, 96.0) };
        let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        let snapshot = gtk::Snapshot::new();
        snapshot.push_clip(&bounds);
        snapshot.push_blur(3.0);
        self.video.snapshot(&snapshot, width, height);
        snapshot.pop();
        snapshot.pop();
        if let (Some(node), Some(renderer)) = (snapshot.to_node(), self.window.renderer()) {
            let texture = renderer.render_texture(node, Some(&bounds));
            self.backdrop.set_paintable(Some(&texture));
        }
    }

    fn toggle_fullscreen(&self) {
        match self.window.is_fullscreen() {
            true => self.window.unfullscreen(),
            false => self.window.fullscreen(),
        }
    }

    fn key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        self.wake();
        let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        if ctrl && matches!(key, gdk::Key::w | gdk::Key::q) {
            self.leave();
            return Stop;
        }
        let (step, in_call) = {
            let state = self.state.borrow();
            (state.step, state.ringing || state.accepted.is_some())
        };
        if self.sheet.card.is_visible() {
            if key == gdk::Key::Escape {
                self.sheet.hide();
                return Stop;
            }
            return Proceed;
        }
        if step > 0 {
            if key == gdk::Key::Escape {
                self.end_tour();
                return Stop;
            }
            return Proceed;
        }
        match key {
            gdk::Key::Return | gdk::Key::KP_Enter if ctrl => self.accept(),
            gdk::Key::F1 => self.show_step(1),
            gdk::Key::F11 => self.toggle_fullscreen(),
            _ if ctrl || modifiers.contains(gdk::ModifierType::ALT_MASK) => return Proceed,
            gdk::Key::f | gdk::Key::F => self.toggle_fullscreen(),
            gdk::Key::m | gdk::Key::M if in_call => self.toggle_microphone(),
            gdk::Key::c | gdk::Key::C if in_call => self.toggle_camera(),
            gdk::Key::p | gdk::Key::P if in_call => {
                let corner = self.state.borrow().corner;
                // Around the window: bottom right, bottom left, top left, top right.
                self.state.borrow_mut().corner = [1, 3, 0, 2][corner];
                self.place_own();
            }
            gdk::Key::v | gdk::Key::V if in_call => self.swap(),
            gdk::Key::F2 if in_call => self.sheet.show(true),
            gdk::Key::h | gdk::Key::H => {
                self.more.button.popdown();
                self.sheet.show(false);
            }
            gdk::Key::F10 | gdk::Key::Menu if in_call => self.more.button.popup(),
            _ => return Proceed,
        }
        Stop
    }

    /// Moves the own picture and the buttons to the view which shows them now.
    fn move_controls(&self, to_call: bool) {
        if let Some(parent) = self.controls.parent().and_downcast::<gtk::Box>() {
            parent.remove(&self.controls);
        }
        self.ring_own.set_child(gtk::Widget::NONE);
        if let Some(parent) = self.own.parent().and_downcast::<gtk::Box>() {
            parent.remove(&self.own);
        }
        if to_call {
            self.call_controls.prepend(&self.controls);
            self.own.set_size_request(240, 135);
            self.own_slot.append(&self.own);
        } else {
            self.ring_controls.append(&self.controls);
            self.own.set_size_request(384, 216);
            self.ring_own.set_child(Some(&self.own));
        }
    }

    fn fill_menu(&self) {
        let devices = self.sound.devices();
        let system = gettext("Default of the system");
        let (code, chosen, before) = {
            let state = self.state.borrow();
            (state.code.clone(), state.chosen, state.menu_devices.clone())
        };
        self.filling.set(true);
        self.menu_code.set_text(&halves(&code));
        let mut cameras: Vec<&str> = self.cameras.iter().map(|c| c.name.as_str()).collect();
        // An empty list would read as “(None)”.
        let instead = match self.offers_camera {
            true => gettext("Default of the system"),
            false => gettext("No camera was found."),
        };
        if cameras.is_empty() {
            cameras.push(&instead);
        }
        fill_list(&self.menu_camera, &cameras, chosen);
        for (list, now, before) in [
            (&self.menu_microphone, &devices.microphones, &before.0),
            (&self.menu_speaker, &devices.speakers, &before.1),
        ] {
            let kept = (list.selected() as usize)
                .checked_sub(1)
                .and_then(|at| before.get(at))
                .and_then(|old| now.iter().position(|d| d.node == old.node))
                .map_or(0, |at| at + 1);
            let mut names = vec![system.as_str()];
            names.extend(now.iter().map(|d| d.name.as_str()));
            fill_list(list, &names, kept);
        }
        self.state.borrow_mut().menu_devices = (devices.microphones, devices.speakers);
        self.filling.set(false);
    }

    fn hear(self: &Rc<Self>, notice: Notice) {
        match notice {
            Notice::Link(url) => {
                self.link.set_text(&shown(&url));
                self.state.borrow_mut().url = url;
            }
            Notice::Code(code) => {
                // Translators: {} is six digits.
                let words = glib::markup_escape_text(&gettext(
                    "Check code {}. Once you talk, compare it with the one your guest sees under “More”. Both the same: nobody in between.",
                ));
                let digits = format!("<b><tt>{}</tt></b>", glib::markup_escape_text(&halves(&code)));
                self.ring_code.set_markup(&fill(words.to_string(), &[&digits]));
                // True for every call, since there is none without it; see docs/development/post-quantum.md.
                // Translators: {} is six digits.
                let tip = gettext(
                    "Encrypted from end to end, also against future quantum computers. Check code {}",
                );
                let tip = fill(tip, &[&halves(&code)]);
                self.badge.set_tooltip_text(Some(&tip));
                self.menu_code.set_text(&halves(&code));
                self.sheet.digits.set_text(&halves(&code));
                let mut state = self.state.borrow_mut();
                if state.code != code {
                    state.checked = false;
                    self.check_word.set_visible(true);
                }
                state.code = code;
            }
            Notice::Ringing => {
                self.end_tour();
                // Help or check code would lie over “Accept” and “Decline”.
                self.sheet.hide();
                self.state.borrow_mut().ringing = true;
                self.stack.set_visible_child_name("ring");
                // Not on “Accept”: a key pressed by chance must not open the microphone.
                self.microphone.button.grab_focus();
                self.window.present();
            }
            Notice::Accepted => {
                {
                    let mut state = self.state.borrow_mut();
                    state.ringing = false;
                    state.accepted = Some(Instant::now());
                }
                self.move_controls(true);
                self.stack.set_visible_child_name("call");
                self.microphone.button.grab_focus();
                self.window.set_focus_visible(false);
                let cookie = self.app.inhibit(
                    Some(&self.window),
                    gtk::ApplicationInhibitFlags::IDLE,
                    Some("Amsel: call"),
                );
                self.state.borrow_mut().inhibited = cookie;
                self.wake();
            }
            Notice::FirstFrame => {
                self.state.borrow_mut().picture = true;
                self.waiting.set_visible(false);
                self.wake();
                let ui = Rc::downgrade(self);
                glib::timeout_add_local_once(Duration::from_millis(200), move || {
                    if let Some(ui) = ui.upgrade() {
                        ui.paint_backdrop();
                    }
                });
            }
            Notice::Interrupted(now) => {
                self.banner.set_visible(now);
                self.wake();
            }
            Notice::Toast(what) => self.show_toast(&what),
            Notice::CameraFailed => {
                self.state.borrow_mut().camera = false;
                self.show_toggles();
                self.show_toast(&gettext("The camera cannot be opened. Another program may use it."));
            }
            Notice::Finished(ended) => self.finish(ended),
        }
    }

    fn show_toast(&self, what: &str) {
        self.toast.set_text(what);
        self.toast.set_visible(true);
        let (toast, what) = (self.toast.clone(), what.to_string());
        glib::timeout_add_local_once(Duration::from_secs(8), move || {
            if toast.text() == what.as_str() {
                toast.set_visible(false);
            }
        });
    }

    fn finish(&self, ended: Result<Ended, String>) {
        self.end_tour();
        self.sheet.hide();
        let (cookie, closing, accepted) = {
            let mut state = self.state.borrow_mut();
            state.finished = true;
            state.ringing = false;
            (std::mem::take(&mut state.inhibited), state.closing, state.accepted.take())
        };
        if cookie != 0 {
            self.app.uninhibit(cookie);
        }
        self.more.button.popdown();
        self.call.set_cursor_from_name(None);
        if closing {
            self.failed.set(ended.is_err());
            self.window.close();
            return;
        }
        match ended {
            Ok(ended) => {
                let reason = match ended.end {
                    Some(End::Guest) if accepted.is_none() && ended.rang => {
                        gettext("Your guest left before you accepted.")
                    }
                    Some(End::Guest) => gettext("Your guest hung up."),
                    Some(End::Lost) => gettext("The connection was lost."),
                    None if accepted.is_none() => gettext("You declined the call."),
                    None => gettext("You hung up."),
                };
                self.ended_reason.set_text(&reason);
                match ended.seconds.filter(|_| accepted.is_some()) {
                    Some(seconds) => {
                        let duration = fill(gettext("Duration {}"), &[&minutes(seconds as u64)]);
                        self.ended_time.set_text(&duration);
                    }
                    None => self.ended_time.set_visible(false),
                }
                self.stack.set_visible_child_name("ended");
                if ended.end.is_none() && !ended.rang {
                    // Stopped by a signal while still waiting.
                    self.window.close();
                }
            }
            Err(what) => {
                self.failed.set(true);
                self.error_text.set_text(&what);
                self.stack.set_visible_child_name("error");
            }
        }
    }
}

/// The introduction: three steps, the first time.
impl Ui {
    fn first_time(self: &Rc<Self>) {
        if !state_file("tour").is_some_and(|f| f.exists()) {
            self.show_step(1);
        }
    }

    fn show_step(self: &Rc<Self>, step: usize) {
        self.state.borrow_mut().step = step;
        while let Some(child) = self.card.first_child() {
            self.card.remove(&child);
        }
        let (title, body, shown): (String, String, &[&str]) = match step {
            1 => (
                gettext("Send the link"),
                gettext("Copy it and send it to one person. They open it in a browser; nothing to install."),
                &[],
            ),
            2 => (
                gettext("Buttons in the call"),
                gettext("They hide after four seconds. Move the mouse or press a key and they are back."),
                &[icons::MIC, icons::VIDEOCAM, icons::MORE_HORIZ, icons::CALL_END],
            ),
            _ => (
                gettext("Check and help"),
                gettext(
                    "Click “Check” next to the lock and compare the digits with your guest. Under “More” you find the help, camera, microphone and speaker.",
                ),
                &[icons::MORE_HORIZ],
            ),
        };
        let heading = classed(text(&title), "title");
        heading.set_halign(gtk::Align::Start);
        self.card.append(&heading);
        let body = text(&body);
        body.set_max_width_chars(42);
        body.set_xalign(0.0);
        body.set_justify(gtk::Justification::Left);
        self.card.append(&body);
        if !shown.is_empty() {
            let line = row(20);
            line.set_margin_top(4);
            for data in shown {
                line.append(&Icon::new(data, 28).area);
            }
            self.card.append(&line);
        }
        let foot = row(8);
        foot.set_margin_top(8);
        let count = fill(gettext("{} of {}"), &[&step.to_string(), &STEPS.to_string()]);
        let count = classed(gtk::Label::new(Some(&count)), "dim-label");
        count.set_hexpand(true);
        count.set_halign(gtk::Align::Start);
        foot.append(&count);
        // `to` is the step to show next; 0 ends the introduction.
        let button = |label: String, to: usize| {
            let button = gtk::Button::with_label(&label);
            let ui = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(ui) = ui.upgrade() {
                    match to {
                        0 => ui.end_tour(),
                        step => ui.show_step(step),
                    }
                }
            });
            foot.append(&button);
            button
        };
        if step < STEPS {
            button(gettext("Skip"), 0);
        }
        if step > 1 {
            button(gettext("Back"), step - 1);
        }
        let next = match step < STEPS {
            true => button(gettext("Next"), step + 1),
            false => button(gettext("Done"), 0),
        };
        next.add_css_class("suggested-action");
        self.card.append(&foot);
        self.card.set_visible(true);
        self.dim.set_visible(true);
        self.dim.queue_draw();
        next.grab_focus();
    }

    fn end_tour(&self) {
        if std::mem::take(&mut self.state.borrow_mut().step) == 0 {
            return;
        }
        self.card.set_visible(false);
        self.dim.set_visible(false);
        if let Some(file) = state_file("tour") {
            let _ = std::fs::write(file, b"1\n");
        }
    }

    /// Dims everything but what the step speaks about.
    fn draw_dim(&self, area: &gtk::DrawingArea, cr: &cairo::Context, width: i32, height: i32) {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.55);
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        cr.rectangle(0.0, 0.0, width.into(), height.into());
        if self.state.borrow().step == 1
            && self.stack.visible_child_name().as_deref() == Some("wait")
            && let Some(bounds) = self.copy.compute_bounds(area)
        {
            let (x, y) = (f64::from(bounds.x()) - 6.0, f64::from(bounds.y()) - 6.0);
            cr.rectangle(x, y, f64::from(bounds.width()) + 12.0, f64::from(bounds.height()) + 12.0);
        }
        let _ = cr.fill();
    }
}
