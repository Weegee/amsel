// SPDX-License-Identifier: GPL-3.0-or-later
//! Trial: the call view with Slint (call.slint). Slint draws buttons, texts and the own picture on
//! the GPU; the guest's picture lies on a surface of its own below the window. With
//! AMSEL_TRIAL_OWN=layer the own picture gets such a surface as well.

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gettextrs::gettext;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Proxy};

use amsel_core::call::{Command, Commands};
use crate::{Options, complain, icons};
use common::{APP, HIDE_AFTER, Notice, OWN, OWN_MARGIN, restrict, send, start_call};
use layers::{Layer, Layers, Video, rounded};

#[path = "common.rs"]
mod common;
#[path = "layers.rs"]
mod layers;

slint::include_modules!();

struct State {
    window: CallWindow,
    layers: Layers,
    video: Video,
    own: Option<Layer>,
    size: (i32, i32),
    commands: Option<Commands>,
    accepted: Option<Instant>,
    picture: bool,
    moved: Instant,
    good: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with(act: impl FnOnce(&mut State)) {
    STATE.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut()
            && let Some(state) = &mut *state
        {
            act(state);
        }
    });
}

fn tell(notice: Notice) {
    let _ = slint::invoke_from_event_loop(move || with(|state| state.hear(notice)));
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
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("femtovg".into()).select()?;
    slint::set_xdg_app_id(APP)?;
    if crate::gstreamer_ready().is_err() {
        return Ok(false);
    }
    let window = CallWindow::new()?;
    window.set_icons(Icons {
        mic: icons::MIC.into(),
        mic_off: icons::MIC_OFF.into(),
        cam: icons::VIDEOCAM.into(),
        cam_off: icons::VIDEOCAM_OFF.into(),
        more: icons::MORE_HORIZ.into(),
        end: icons::CALL_END.into(),
        lock: icons::LOCK.into(),
    });
    window.set_words(Words {
        microphone: gettext("Microphone").into(),
        muted: gettext("Muted").into(),
        camera: gettext("Camera").into(),
        camera_off: gettext("Camera off").into(),
        more: gettext("More").into(),
        hang_up: gettext("Hang up").into(),
        muted_note: gettext("Your microphone is off.").into(),
    });
    window.on_answer(|| with(|s| s.send(Command::Accept)));
    window.on_hang_up(|| with(|s| s.send(Command::HangUp)));
    window.on_moved(|| with(State::wake));
    window.on_toggle_microphone(|| {
        with(|s| {
            let on = !s.window.get_microphone();
            s.window.set_microphone(on);
            s.send(Command::Microphone(on));
        });
    });
    window.on_toggle_camera(|| {
        with(|s| {
            let on = !s.window.get_camera();
            s.window.set_camera(on);
            s.send(Command::Camera(on));
            if let (Some(own), false) = (&s.own, on) {
                s.layers.hide(own);
                s.layers.pump();
            }
        });
    });
    window.window().on_close_requested(|| {
        with(|s| s.send(Command::HangUp));
        slint::CloseRequestResponse::KeepWindowShown
    });
    window.show()?;

    // The surface exists once the loop runs, so the rest waits for it.
    let begin = Rc::new(Timer::default());
    let (signal, again) = (signal.clone(), begin.clone());
    let options = RefCell::new(Some(options));
    begin.start(TimerMode::Repeated, Duration::from_millis(10), move || {
        let Ok((connection, surface)) = surface(&window) else { return };
        again.stop();
        let Some(options) = options.borrow_mut().take() else { return };
        if let Err(e) = begin_call(&window, connection, surface, &options, signal.clone(), restricted) {
            complain(&format!("{e:#}"), "");
            let _ = slint::quit_event_loop();
        }
    });
    let ticker = Timer::default();
    ticker.start(TimerMode::Repeated, Duration::from_millis(250), || with(State::tick));
    slint::run_event_loop_until_quit()?;
    Ok(STATE.with(|state| state.borrow_mut().take()).is_some_and(|s| s.good))
}

/// The connection and the surface Slint draws on.
fn surface(window: &CallWindow) -> Result<(Connection, WlSurface)> {
    let handle = window.window().window_handle();
    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
        (handle.display_handle()?.as_raw(), handle.window_handle()?.as_raw())
    else {
        bail!("no Wayland")
    };
    // SAFETY: both live until the event loop ends, and what uses them is dropped right after it.
    let (backend, id) = unsafe {
        let backend = Backend::from_foreign_display(display.display.as_ptr().cast());
        (backend, ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast())?)
    };
    let connection = Connection::from_backend(backend);
    let surface = WlSurface::from_id(&connection, id)?;
    Ok((connection, surface))
}

fn begin_call(
    window: &CallWindow,
    connection: Connection,
    surface: WlSurface,
    options: &Options,
    signal: Arc<AtomicUsize>,
    restricted: &'static str,
) -> Result<()> {
    let mut layers = Layers::new(connection, surface, false)?;
    let video = Video::new(&mut layers, tell)?;
    let own = std::env::var("AMSEL_TRIAL_OWN").is_ok_and(|v| v == "layer").then(|| layers.layer(Some(12)));
    let sink = video.sink.clone();
    let mut state = State {
        window: window.clone_strong(),
        layers,
        video,
        own,
        size: (0, 0),
        commands: None,
        accepted: None,
        picture: false,
        moved: Instant::now(),
        good: true,
    };
    state.commands = Some(start_call(options, signal, restricted, sink, tell)?);
    STATE.with(|s| *s.borrow_mut() = Some(state));
    Ok(())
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
                self.window.set_in_call(true);
                self.layers.stay_awake();
                self.wake();
            }
            Notice::FirstFrame => {
                self.picture = true;
                self.video.fit(&mut self.layers);
                self.wake();
            }
            Notice::Own(own) if self.accepted.is_some() && self.window.get_camera() => match &mut self.own {
                Some(layer) => {
                    let from = (own.width, own.height);
                    let _ = self.layers.show(layer, OWN, OWN, None, |to| rounded(&own.rgba, from, to, OWN));
                    self.layers.pump();
                }
                None => {
                    let size = (own.width as u32, own.height as u32);
                    let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&own.rgba, size.0, size.1);
                    self.window.set_own(Image::from_rgba8(pixels));
                    self.window.set_own_here(true);
                }
            },
            Notice::Own(_) => {}
            Notice::Small(small, w, h) => {
                self.tick();
                self.video.fit(&mut self.layers);
                let _ = self.video.paint_backdrop(&mut self.layers, &small, (w, h));
                self.layers.pump();
            }
            Notice::Finished(good) => {
                self.good = good;
                let _ = slint::quit_event_loop();
            }
        }
    }

    fn wake(&mut self) {
        self.moved = Instant::now();
        self.window.set_shown(true);
    }

    fn tick(&mut self) {
        let scale = self.window.window().scale_factor();
        let size = self.window.window().size().to_logical(scale);
        let size = (size.width as i32, size.height as i32);
        if size != self.size {
            self.size = size;
            let _ = self.video.resize(&mut self.layers, size);
            if let Some(own) = &self.own {
                self.layers.place(own, size.0 - OWN.0 - OWN_MARGIN, size.1 - OWN.1 - OWN_MARGIN);
            }
            self.layers.done();
        }
        if self.picture && !self.window.get_busy() && self.moved.elapsed() >= HIDE_AFTER {
            self.window.set_shown(false);
        }
        if let Some(accepted) = self.accepted.filter(|_| self.window.get_shown()) {
            let seconds = accepted.elapsed().as_secs();
            self.window.set_time(format!("{:02}:{:02}", seconds / 60, seconds % 60).into());
        }
    }
}
