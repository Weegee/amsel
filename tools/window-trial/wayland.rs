// SPDX-License-Identifier: GPL-3.0-or-later
//! Trial: the call view as a Wayland window of our own. Every part of it lies on a surface of its
//! own; cairo and pango draw buttons and text, and only when one of them changes.

use std::f64::consts::{PI, TAU};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopSignal};
use calloop_wayland_source::WaylandSource;
use gettextrs::gettext;
use pangocairo::{cairo, pango};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use smithay_client_toolkit::seat::pointer::{
    PointerEvent, PointerEventKind, PointerHandler, cursor_shape::CursorShapeManager,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::xdg::window::{Window, WindowConfigure, WindowDecorations, WindowHandler};
use smithay_client_toolkit::shm::{Shm, ShmHandler, slot::SlotPool};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use svgtypes::{SimplePathSegment, SimplifyingPathParser};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};

use amsel_core::call::{Command, Commands};
use crate::{Options, complain, icons};
use common::{APP, HIDE_AFTER, Notice, OWN, OWN_MARGIN, restrict, send, start_call};
use layers::{Layer, Layers, Video, rounded};

#[path = "common.rs"]
mod common;
#[path = "layers.rs"]
mod layers;

/// The strip at the bottom with the shade and the buttons, and the badge at the top left.
const STRIP: i32 = 220;
const BADGE: (i32, i32) = (85, 31);
/// The middle of each button, from the middle of the window and from its lower edge.
const BUTTONS: [f64; 4] = [-169.0, -67.0, 35.0, 169.0];
const BUTTON_UP: f64 = 71.0;
const RADIUS: f64 = 29.0;

struct State {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    pool: SlotPool,
    cursors: Option<CursorShapeManager>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<(wl_pointer::WlPointer, Option<WpCursorShapeDeviceV1>)>,
    entered: u32,
    window: Window,
    size: (i32, i32),
    ctrl: bool,
    stop: LoopSignal,

    layers: Layers,
    video: Video,
    own: Layer,
    strip: Layer,
    badge: Layer,
    commands: Option<Commands>,
    microphone: bool,
    camera: bool,
    hover: Option<usize>,
    accepted: Option<Instant>,
    picture: bool,
    moved: Instant,
    shown: bool,
    seconds: Option<u64>,
    good: bool,
}

pub fn run(options: Options, signal: Arc<AtomicUsize>) -> ExitCode {
    match window(options, &signal) {
        Ok(true) => match signal.load(Relaxed) {
            0 => ExitCode::SUCCESS,
            n => ExitCode::from(128 + n as u8),
        },
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            complain(&format!("{e:#}"), "");
            ExitCode::FAILURE
        }
    }
}

fn window(options: Options, signal: &Arc<AtomicUsize>) -> Result<bool> {
    let restricted = restrict();
    let connection = Connection::connect_to_env()?;
    if crate::gstreamer_ready().is_err() {
        return Ok(false);
    }
    let (globals, queue) = registry_queue_init::<State>(&connection)?;
    let hand = queue.handle();
    let mut events: EventLoop<State> = EventLoop::try_new()?;
    WaylandSource::new(connection.clone(), queue).insert(events.handle()).ok().context("Wayland events")?;
    let (tell, notices) = calloop::channel::channel::<Notice>();
    events
        .handle()
        .insert_source(notices, |event, (), state| {
            if let calloop::channel::Event::Msg(notice) = event {
                state.hear(notice);
            }
        })
        .ok()
        .context("notices")?;
    events
        .handle()
        .insert_source(Timer::from_duration(Duration::from_millis(250)), |_, (), state| {
            state.tick();
            TimeoutAction::ToDuration(Duration::from_millis(250))
        })
        .ok()
        .context("timer")?;

    let compositor = CompositorState::bind(&globals, &hand)?;
    let shell = XdgShell::bind(&globals, &hand)?;
    let shm = Shm::bind(&globals, &hand)?;
    let window =
        shell.create_window(compositor.create_surface(&hand), WindowDecorations::RequestServer, &hand);
    window.set_title("Amsel");
    window.set_app_id(APP);
    window.set_min_size(Some((480, 360)));
    window.commit();

    let teller = tell.clone();
    let mut layers = Layers::new(connection, window.wl_surface().clone(), true)?;
    let video = Video::new(&mut layers, move |notice| drop(teller.send(notice)))?;
    let mut state = State {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &hand),
        outputs: OutputState::new(&globals, &hand),
        pool: SlotPool::new(1 << 20, &shm)?,
        shm,
        cursors: CursorShapeManager::bind(&globals, &hand).ok(),
        keyboard: None,
        pointer: None,
        entered: 0,
        window,
        size: (1000, 700),
        ctrl: false,
        stop: events.get_signal(),
        strip: layers.layer(None),
        badge: layers.layer(None),
        own: layers.layer(Some(12)),
        layers,
        video,
        commands: None,
        microphone: true,
        camera: true,
        hover: None,
        accepted: None,
        picture: false,
        moved: Instant::now(),
        shown: false,
        seconds: None,
        good: true,
    };
    let sink = state.video.sink.clone();
    let commands =
        start_call(&options, signal.clone(), restricted, sink, move |notice| drop(tell.send(notice)))?;
    state.commands = Some(commands);
    events.run(None, &mut state, |_| {})?;
    Ok(state.good)
}

fn icon(cr: &cairo::Context, data: &str, (x, y): (f64, f64), size: f64) {
    let _ = cr.save();
    cr.translate(x - size / 2.0, y - size / 2.0);
    cr.scale(size / 960.0, size / 960.0);
    cr.translate(0.0, 960.0);
    let mut at = (0.0, 0.0);
    for segment in SimplifyingPathParser::from(data).flatten() {
        match segment {
            SimplePathSegment::MoveTo { x, y } => {
                cr.move_to(x, y);
                at = (x, y);
            }
            SimplePathSegment::LineTo { x, y } => {
                cr.line_to(x, y);
                at = (x, y);
            }
            SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => {
                cr.curve_to(x1, y1, x2, y2, x, y);
                at = (x, y);
            }
            SimplePathSegment::Quadratic { x1, y1, x, y } => {
                let third = |from: f64, to: f64| from + (to - from) * 2.0 / 3.0;
                cr.curve_to(third(at.0, x1), third(at.1, y1), third(x, x1), third(y, y1), x, y);
                at = (x, y);
            }
            SimplePathSegment::ClosePath => cr.close_path(),
        }
    }
    let _ = cr.fill();
    let _ = cr.restore();
}

/// White text with a dark edge, its middle at `x`.
fn words(cr: &cairo::Context, what: &str, font: &str, (x, y): (f64, f64)) {
    let layout = pangocairo::functions::create_layout(cr);
    layout.set_font_description(Some(&pango::FontDescription::from_string(font)));
    layout.set_text(what);
    let (width, height) = layout.pixel_size();
    cr.move_to(x - f64::from(width) / 2.0, y - f64::from(height) / 2.0);
    pangocairo::functions::layout_path(cr, &layout);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.35);
    cr.set_line_width(2.5);
    let _ = cr.stroke_preserve();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    let _ = cr.fill();
}

fn pill(cr: &cairo::Context, (x, y): (f64, f64), (w, h): (f64, f64), r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}

/// Lets cairo draw into the memory of a buffer.
fn paint(pixels: &mut [u8], (w, h): (i32, i32), draw: impl FnOnce(&cairo::Context)) {
    // SAFETY: the surface is finished before `pixels` ends.
    let surface = unsafe {
        cairo::ImageSurface::create_for_data_unsafe(pixels.as_mut_ptr(), cairo::Format::ARgb32, w, h, w * 4)
    };
    if let Ok(surface) = surface {
        if let Ok(cr) = cairo::Context::new(&surface) {
            draw(&cr);
        }
        surface.finish();
    }
}

impl State {
    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            send(commands, command);
        }
    }

    fn hear(&mut self, notice: Notice) {
        match notice {
            Notice::Accepted => {
                self.accepted = Some(Instant::now());
                self.layers.stay_awake();
                self.wake();
            }
            Notice::FirstFrame => {
                self.picture = true;
                self.video.fit(&mut self.layers);
                self.wake();
            }
            Notice::Own(own) if self.camera && self.accepted.is_some() => {
                let from = (own.width, own.height);
                let _ =
                    self.layers.show(&mut self.own, OWN, OWN, None, |to| rounded(&own.rgba, from, to, OWN));
                self.layers.pump();
            }
            Notice::Small(small, w, h) => {
                self.video.fit(&mut self.layers);
                let _ = self.video.paint_backdrop(&mut self.layers, &small, (w, h));
                self.layers.pump();
            }
            Notice::Own(_) => {}
            Notice::Finished(good) => {
                self.good = good;
                self.stop.stop();
            }
        }
    }

    fn tick(&mut self) {
        let hide = self.picture && self.hover.is_none() && self.moved.elapsed() >= HIDE_AFTER;
        if hide && self.shown {
            self.shown = false;
            self.seconds = None;
            self.layers.hide(&self.strip);
            self.layers.hide(&self.badge);
            self.layers.pump();
            self.cursor(false);
        }
        self.draw_badge();
    }

    fn wake(&mut self) {
        self.moved = Instant::now();
        if !self.shown && self.accepted.is_some() {
            self.shown = true;
            self.cursor(true);
            self.draw_strip();
            self.draw_badge();
        }
    }

    fn cursor(&self, shown: bool) {
        match &self.pointer {
            Some((_, Some(shape))) if shown => shape.set_shape(self.entered, Shape::Default),
            Some((pointer, _)) if !shown => pointer.set_cursor(self.entered, None, 0, 0),
            _ => {}
        }
    }

    fn draw_badge(&mut self) {
        let now = self.accepted.map(|a| a.elapsed().as_secs());
        if !self.shown || now == self.seconds {
            return;
        }
        self.seconds = now;
        let time = now.map_or(String::new(), |s| format!("{:02}:{:02}", s / 60, s % 60));
        let _ = self.layers.show(&mut self.badge, BADGE, BADGE, None, |pixels| {
            paint(pixels, BADGE, |cr| {
                pill(cr, (0.0, 0.0), (BADGE.0.into(), BADGE.1.into()), 10.0);
                cr.set_source_rgba(0.08, 0.086, 0.1, 0.82);
                let _ = cr.fill();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                icon(cr, icons::LOCK, (21.0, 15.5), 18.0);
                words(cr, &time, "Noto Sans 10", (55.0, 15.5));
            });
        });
        self.layers.pump();
    }

    fn draw_strip(&mut self) {
        if !self.shown {
            return;
        }
        let size = (self.size.0, STRIP);
        let middle = f64::from(size.0) / 2.0;
        let (microphone, camera, hover) = (self.microphone, self.camera, self.hover);
        let faces = [
            if microphone { (icons::MIC, gettext("Microphone")) } else { (icons::MIC_OFF, gettext("Muted")) },
            if camera {
                (icons::VIDEOCAM, gettext("Camera"))
            } else {
                (icons::VIDEOCAM_OFF, gettext("Camera off"))
            },
            (icons::MORE_HORIZ, gettext("More")),
            (icons::CALL_END, gettext("Hang up")),
        ];
        let _ = self.layers.show(&mut self.strip, size, size, None, |pixels| {
            paint(pixels, size, |cr| {
                let shade = cairo::LinearGradient::new(0.0, 0.0, 0.0, STRIP.into());
                shade.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.0);
                shade.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.7);
                let _ = cr.set_source(&shade);
                let _ = cr.paint();
                for (n, (data, word)) in faces.iter().enumerate() {
                    let (x, y) = (middle + BUTTONS[n], f64::from(STRIP) - BUTTON_UP);
                    let off = (n == 0 && !microphone) || (n == 1 && !camera);
                    let over = hover == Some(n);
                    let (r, g, b, a) = match (n, off) {
                        (3, _) if over => (0.70, 0.14, 0.09, 1.0),
                        (3, _) => (0.85, 0.18, 0.13, 1.0),
                        (_, true) => (0.98, 0.78, 0.75, 1.0),
                        _ if over => (0.23, 0.24, 0.28, 1.0),
                        _ => (0.11, 0.11, 0.13, 0.82),
                    };
                    cr.arc(x, y, RADIUS, 0.0, TAU);
                    cr.set_source_rgba(r, g, b, a);
                    let _ = cr.fill();
                    match off {
                        true => cr.set_source_rgb(0.54, 0.07, 0.04),
                        false => cr.set_source_rgb(1.0, 1.0, 1.0),
                    }
                    icon(cr, data, (x, y), 28.0);
                    words(cr, word, "Noto Sans Semi-Bold 8.5", (x, y + 43.0));
                }
                if !microphone {
                    let text = gettext("Your microphone is off.");
                    pill(cr, (middle - 100.0, 58.0), (200.0, 32.0), 10.0);
                    cr.set_source_rgba(0.08, 0.086, 0.1, 0.82);
                    let _ = cr.fill();
                    words(cr, &text, "Noto Sans 10", (middle, 74.0));
                }
            });
        });
        self.layers.pump();
    }

    fn press(&mut self, button: usize) {
        match button {
            0 => {
                self.microphone = !self.microphone;
                self.send(Command::Microphone(self.microphone));
            }
            1 => {
                self.camera = !self.camera;
                self.send(Command::Camera(self.camera));
                if !self.camera {
                    self.layers.hide(&self.own);
                }
            }
            3 => self.send(Command::HangUp),
            _ => {}
        }
        self.wake();
        self.draw_strip();
    }

    /// The button at a place in the window.
    fn at(&self, (x, y): (f64, f64)) -> Option<usize> {
        let middle = f64::from(self.size.0) / 2.0;
        let up = f64::from(self.size.1) - BUTTON_UP;
        BUTTONS.iter().position(|b| (x - middle - b).hypot(y - up) <= RADIUS)
    }

    fn laid_out(&mut self) -> Result<()> {
        let (w, h) = self.size;
        // The window itself is black; all the rest lies above it.
        let (buffer, pixels) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Xrgb8888)?;
        pixels.fill(0);
        buffer.attach_to(self.window.wl_surface())?;
        self.window.wl_surface().damage_buffer(0, 0, w, h);
        self.layers.place(&self.strip, 0, h - STRIP);
        self.layers.place(&self.badge, 12, 12);
        self.layers.place(&self.own, w - OWN.0 - OWN_MARGIN, h - OWN.1 - OWN_MARGIN);
        self.video.resize(&mut self.layers, self.size)?;
        self.draw_strip();
        self.layers.done();
        Ok(())
    }
}

impl WindowHandler for State {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.send(Command::HangUp);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let side = |new: Option<std::num::NonZeroU32>, old| new.map_or(old, |v| v.get() as i32);
        self.size = (side(configure.new_size.0, self.size.0), side(configure.new_size.1, self.size.1));
        if let Err(e) = self.laid_out() {
            complain(&format!("{e:#}"), "");
        }
    }
}

impl KeyboardHandler for State {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.wake();
        match event.keysym {
            Keysym::Return if self.ctrl => self.send(Command::Accept),
            Keysym::w | Keysym::q if self.ctrl => self.send(Command::HangUp),
            Keysym::m | Keysym::M if !self.ctrl => self.press(0),
            Keysym::c | Keysym::C if !self.ctrl => self.press(1),
            _ => {}
        }
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.ctrl = modifiers.ctrl;
    }
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let over = match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.entered = serial;
                    self.cursor(self.shown);
                    self.at(event.position)
                }
                PointerEventKind::Motion { .. } => {
                    self.wake();
                    self.at(event.position)
                }
                PointerEventKind::Press { button: 0x110, .. } => {
                    self.wake();
                    if let Some(button) = self.at(event.position) {
                        self.press(button);
                    }
                    continue;
                }
                PointerEventKind::Leave { .. } => None,
                _ => continue,
            };
            if over != self.hover {
                self.hover = over;
                self.draw_strip();
            }
        }
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        hand: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard(hand, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(hand, &seat).ok().map(|pointer| {
                let shape = self.cursors.as_ref().map(|c| c.get_shape_device(&pointer, hand));
                (pointer, shape)
            });
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard => drop(self.keyboard.take().map(|k| k.release())),
            Capability::Pointer => drop(self.pointer.take().map(|(p, _)| p.release())),
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(State);
delegate_dispatch2!(State);
