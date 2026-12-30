// SPDX-License-Identifier: GPL-3.0-or-later
//! What the compositor says and what it is asked for: size, keys, pointer, fingers, clipboard. What
//! any of it means for the call is decided in `window`.

use std::io::{Read, Write};

use anyhow::Result;
use calloop::LoopHandle;
use smithay_client_toolkit::activation::{ActivationHandler, ActivationState, RequestData};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, SurfaceData};
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, WritePipe};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use smithay_client_toolkit::seat::pointer::{
    BTN_LEFT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
};
use smithay_client_toolkit::seat::touch::TouchHandler;
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::window::{
    DecorationMode, Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::{XdgShell, XdgSurface};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_data_device::WlDataDevice;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_data_source::WlDataSource;
use wayland_client::protocol::wl_keyboard::WlKeyboard;
use wayland_client::protocol::wl_output::{Transform, WlOutput};
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::WlTouch;
use wayland_client::{Connection, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};

use crate::layers::Layers;
use crate::window::{APP, App};

type Hand = QueueHandle<App>;

/// The size of a new window with a call.
pub const SIZE: (i32, i32) = (960, 640);
/// How far one step of a mouse wheel goes.
const NOTCH: f64 = 53.0;

pub struct Wayland {
    hand: Hand,
    connection: Connection,
    events: LoopHandle<'static, App>,
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    activation: Option<ActivationState>,
    clipboard: Option<DataDeviceManagerState>,
    window: Window,
    /// Kept so that the compositor goes on telling the scale.
    fraction: Option<WpFractionalScaleV1>,
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<ThemedPointer>,
    touch: Option<WlTouch>,
    /// The finger which counts; others are ignored.
    finger: Option<(i32, (f64, f64))>,
    device: Option<DataDevice>,
    copied: Option<(CopyPasteSource, String)>,
    /// Of the last key or button, which the compositor wants to see for some wishes.
    serial: u32,
    modifiers: Modifiers,
    full_screen: bool,
    floating: bool,
    /// The compositor draws no frame, so the window is moved by its empty places.
    bare: bool,
    pub layers: Layers,
    pub configured: bool,
    pub size: (i32, i32),
    /// The keyboard is in this window.
    pub focused: bool,
    pub scale: f64,
    shaped: (i32, i32),
    least: (i32, i32),
}

/// Belongs to the objects which tell how large a unit of the window is in pixels.
struct Fraction;

impl Dispatch2<WpFractionalScaleManagerV1, App> for Fraction {
    fn event(
        &self,
        _: &mut App,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as Proxy>::Event,
        _: &Connection,
        _: &Hand,
    ) {
    }
}

impl Dispatch2<WpFractionalScaleV1, App> for Fraction {
    fn event(
        &self,
        app: &mut App,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &Hand,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            app.wayland.scale = f64::from(scale) / 120.0;
            app.changed();
        }
    }
}

impl Wayland {
    pub fn new(
        globals: &GlobalList,
        hand: &Hand,
        connection: &Connection,
        events: LoopHandle<'static, App>,
        title: &str,
        size: (i32, i32),
    ) -> Result<Wayland> {
        let compositor = CompositorState::bind(globals, hand)?;
        let shell = XdgShell::bind(globals, hand)?;
        let surface = compositor.create_surface(hand);
        let fraction = globals.bind::<WpFractionalScaleManagerV1, _, _>(hand, 1..=1, Fraction).ok();
        let fraction = fraction.map(|manager| manager.get_fractional_scale(&surface, hand, Fraction));
        let window = shell.create_window(surface, WindowDecorations::RequestServer, hand);
        window.set_title(title);
        window.set_app_id(APP);
        window.commit();
        Ok(Wayland {
            hand: hand.clone(),
            events,
            registry: RegistryState::new(globals),
            seats: SeatState::new(globals, hand),
            outputs: OutputState::new(globals, hand),
            compositor,
            shm: Shm::bind(globals, hand)?,
            activation: ActivationState::bind(globals, hand).ok(),
            clipboard: DataDeviceManagerState::bind(globals, hand).ok(),
            layers: Layers::new(connection.clone(), window.wl_surface().clone())?,
            connection: connection.clone(),
            window,
            fraction,
            seat: None,
            keyboard: None,
            focused: false,
            pointer: None,
            touch: None,
            finger: None,
            device: None,
            copied: None,
            serial: 0,
            modifiers: Modifiers::default(),
            full_screen: false,
            floating: true,
            bare: false,
            configured: false,
            size,
            scale: 1.0,
            shaped: (0, 0),
            least: (0, 0),
        })
    }

    /// Tells the compositor how small the window may get. True if it had to grow for that.
    pub fn needs(&mut self, least: (i32, i32)) -> bool {
        if self.least != least {
            self.least = least;
            self.window.set_min_size(Some((least.0 as u32, least.1 as u32)));
        }
        let size = (self.size.0.max(least.0), self.size.1.max(least.1));
        let grows = self.floating && size != self.size;
        if grows {
            self.size = size;
        }
        grows
    }

    /// Makes room for what was added, so that nobody has to look for it. True if it did.
    pub fn grow(&mut self, height: i32) -> bool {
        let grows = self.floating && height > self.size.1;
        if grows {
            self.size.1 = height;
        }
        grows
    }

    /// Names the size of the window, which the layers above it do not change. True if it is new.
    pub fn shape(&mut self) -> bool {
        let new = self.shaped != self.size;
        if new {
            self.shaped = self.size;
            self.window.set_window_geometry(0, 0, self.size.0 as u32, self.size.1 as u32);
        }
        new
    }

    pub fn cursor(&self, shown: bool) {
        if let Some(pointer) = &self.pointer {
            // It fails only while the pointer is elsewhere.
            let _ = match shown {
                true => pointer.set_cursor(&self.connection, CursorIcon::Default),
                false => pointer.hide_cursor(),
            };
        }
    }

    pub fn toggle_full_screen(&self) {
        match self.full_screen {
            true => self.window.unset_fullscreen(),
            false => self.window.set_fullscreen(None),
        }
    }

    pub fn copy(&mut self, what: String) {
        if let (Some(clipboard), Some(device)) = (&self.clipboard, &self.device) {
            let kinds = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
            let source = clipboard.create_copy_paste_source(&self.hand, kinds);
            source.set_selection(device, self.serial);
            self.copied = Some((source, what));
        }
    }

    /// Gives the words of the clipboard to `then`, on a thread of its own: whoever offers them may
    /// take his time, or be this program.
    pub fn paste(&self, then: impl FnOnce(String) + Send + 'static) {
        let Some(offer) = self.device.as_ref().and_then(|device| device.data().selection_offer()) else {
            return;
        };
        let kinds = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
        let kind =
            offer.with_mime_types(|there| kinds.into_iter().find(|kind| there.iter().any(|t| t == kind)));
        let Some(pipe) = kind.and_then(|kind| offer.receive(kind.into()).ok()) else { return };
        std::thread::spawn(move || {
            let mut what = Vec::new();
            // No address and no key is longer.
            if pipe.take(4096).read_to_end(&mut what).is_ok() {
                then(String::from_utf8_lossy(&what).into_owned());
            }
        });
    }

    /// Somebody calls: the window comes to the front, or its entry in the task bar lights up.
    pub fn ask_for_attention(&self) {
        if let Some(activation) = &self.activation {
            let request = RequestData {
                app_id: Some(APP.to_string()),
                seat_and_serial: self.seat.clone().map(|seat| (seat, self.serial)),
                surface: Some(self.window.wl_surface().clone()),
                udata: (),
            };
            activation.request_token(&self.hand, request);
        }
    }
}

impl ActivationHandler for App {
    type RequestUdata = ();

    fn new_token(&mut self, token: String, _: &RequestData<()>) {
        if let Some(activation) = &self.wayland.activation {
            activation.activate::<App>(self.wayland.window.wl_surface(), token);
        }
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &Hand, _: &Window) {
        self.close();
    }

    fn configure(&mut self, _: &Connection, _: &Hand, _: &Window, configure: WindowConfigure, _: u32) {
        let wayland = &mut self.wayland;
        let side = |new: Option<std::num::NonZeroU32>, old| new.map_or(old, |v| v.get() as i32);
        // Without a size the window chooses, and keeps what it had.
        let (width, height) = configure.new_size;
        wayland.size = (side(width, wayland.size.0), side(height, wayland.size.1));
        wayland.full_screen = configure.is_fullscreen();
        wayland.floating = !configure.is_fullscreen() && !configure.is_maximized() && !configure.is_tiled();
        wayland.bare = configure.decoration_mode == DecorationMode::Client;
        wayland.configured = true;
        self.changed();
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &Hand,
        _: &WlKeyboard,
        _: &WlSurface,
        serial: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.wayland.serial = serial;
        self.wayland.focused = true;
        self.changed();
    }

    fn leave(&mut self, _: &Connection, _: &Hand, _: &WlKeyboard, _: &WlSurface, _: u32) {
        self.wayland.focused = false;
        self.changed();
    }

    fn press_key(&mut self, _: &Connection, _: &Hand, _: &WlKeyboard, serial: u32, event: KeyEvent) {
        self.wayland.serial = serial;
        let held = self.wayland.modifiers;
        self.key(event.keysym, (held.ctrl, held.shift, held.alt), false, event.utf8.as_deref());
    }

    fn repeat_key(&mut self, _: &Connection, _: &Hand, _: &WlKeyboard, _: u32, event: KeyEvent) {
        let held = self.wayland.modifiers;
        self.key(event.keysym, (held.ctrl, held.shift, held.alt), true, event.utf8.as_deref());
    }

    fn release_key(&mut self, _: &Connection, _: &Hand, _: &WlKeyboard, _: u32, _: KeyEvent) {}

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &Hand,
        _: &WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.wayland.modifiers = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &Hand, _: &WlPointer, events: &[PointerEvent]) {
        for event in events {
            match event.kind {
                PointerEventKind::Enter { .. } => {
                    self.point(event.position);
                    self.wayland.cursor(self.model.chrome);
                }
                PointerEventKind::Motion { .. } => self.point(event.position),
                PointerEventKind::Leave { .. } => self.point_away(),
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    self.wayland.serial = serial;
                    let used = self.press(event.position);
                    if let Some(seat) = self.wayland.seat.as_ref().filter(|_| !used && self.wayland.bare) {
                        self.wayland.window.move_(seat, serial);
                    }
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } => self.release(event.position),
                PointerEventKind::Axis { ref vertical, .. } => {
                    let steps = f64::from(vertical.value120) / 120.0;
                    self.scroll(if steps == 0.0 { vertical.absolute } else { steps * NOTCH });
                }
                _ => {}
            }
        }
    }
}

impl TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &Hand,
        _: &WlTouch,
        serial: u32,
        _: u32,
        _: WlSurface,
        id: i32,
        at: (f64, f64),
    ) {
        if self.wayland.finger.is_none() {
            self.wayland.finger = Some((id, at));
            self.wayland.serial = serial;
            self.press(at);
        }
    }

    fn up(&mut self, _: &Connection, _: &Hand, _: &WlTouch, _: u32, _: u32, id: i32) {
        if let Some((_, at)) = self.wayland.finger.take_if(|(finger, _)| *finger == id) {
            self.release(at);
            // A finger which is gone does not rest on anything.
            self.point_away();
        }
    }

    fn motion(&mut self, _: &Connection, _: &Hand, _: &WlTouch, _: u32, id: i32, at: (f64, f64)) {
        if let Some((_, last)) = self.wayland.finger.as_mut().filter(|(finger, _)| *finger == id) {
            let by = last.1 - at.1;
            *last = at;
            self.scroll(by);
        }
    }

    fn shape(&mut self, _: &Connection, _: &Hand, _: &WlTouch, _: i32, _: f64, _: f64) {}

    fn orientation(&mut self, _: &Connection, _: &Hand, _: &WlTouch, _: i32, _: f64) {}

    fn cancel(&mut self, _: &Connection, _: &Hand, _: &WlTouch) {
        self.wayland.finger = None;
        self.point_away();
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.wayland.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &Hand, _: WlSeat) {}

    fn new_capability(&mut self, _: &Connection, hand: &Hand, seat: WlSeat, capability: Capability) {
        let wayland = &mut self.wayland;
        if wayland.seat.is_none() {
            wayland.device = wayland.clipboard.as_ref().map(|c| c.get_data_device(hand, &seat));
            wayland.seat = Some(seat.clone());
        }
        match capability {
            Capability::Keyboard if wayland.keyboard.is_none() => {
                let events = wayland.events.clone();
                let again = Box::new(|app: &mut App, _: &WlKeyboard, event: KeyEvent| {
                    let held = app.wayland.modifiers;
                    let held = (held.ctrl, held.shift, held.alt);
                    app.key(event.keysym, held, true, event.utf8.as_deref());
                });
                wayland.keyboard =
                    wayland.seats.get_keyboard_with_repeat(hand, &seat, None, events, again).ok();
            }
            Capability::Pointer if wayland.pointer.is_none() => {
                let surface = wayland.compositor.create_surface(hand);
                let shm = wayland.shm.wl_shm();
                wayland.pointer = wayland
                    .seats
                    .get_pointer_with_theme::<App, SurfaceData<()>>(
                        hand,
                        &seat,
                        shm,
                        surface,
                        ThemeSpec::System,
                    )
                    .ok();
            }
            Capability::Touch if wayland.touch.is_none() => {
                wayland.touch = wayland.seats.get_touch(hand, &seat).ok();
            }
            _ => {}
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &Hand, _: WlSeat, capability: Capability) {
        match capability {
            Capability::Keyboard => drop(self.wayland.keyboard.take().map(|keyboard| keyboard.release())),
            Capability::Pointer => {
                self.wayland.pointer = None;
                self.point_away();
            }
            Capability::Touch => drop(self.wayland.touch.take().map(|touch| touch.release())),
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &Hand, seat: WlSeat) {
        if self.wayland.seat.as_ref() == Some(&seat) {
            self.wayland.seat = None;
            self.wayland.device = None;
        }
    }
}

impl DataSourceHandler for App {
    fn accept_mime(&mut self, _: &Connection, _: &Hand, _: &WlDataSource, _: Option<String>) {}

    fn send_request(&mut self, _: &Connection, _: &Hand, _: &WlDataSource, _: String, mut to: WritePipe) {
        if let Some((_, what)) = &self.wayland.copied {
            let _ = to.write_all(what.as_bytes());
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &Hand, source: &WlDataSource) {
        self.wayland.copied.take_if(|(own, _)| own.inner() == source);
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &Hand, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &Hand, _: &WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &Hand, _: &WlDataSource, _: DndAction) {}
}

/// Nothing is ever dropped onto the window; what is pasted is asked for by `paste`.
impl DataDeviceHandler for App {
    fn enter(&mut self, _: &Connection, _: &Hand, _: &WlDataDevice, _: f64, _: f64, _: &WlSurface) {}
    fn leave(&mut self, _: &Connection, _: &Hand, _: &WlDataDevice) {}
    fn motion(&mut self, _: &Connection, _: &Hand, _: &WlDataDevice, _: f64, _: f64) {}
    fn selection(&mut self, _: &Connection, _: &Hand, _: &WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &Hand, _: &WlDataDevice) {}
}

impl DataOfferHandler for App {
    fn source_actions(&mut self, _: &Connection, _: &Hand, _: &mut DragOffer, _: DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &Hand, _: &mut DragOffer, _: DndAction) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &Hand, surface: &WlSurface, factor: i32) {
        // Only for compositors which know no fractions.
        if self.wayland.fraction.is_none() && surface == self.wayland.window.wl_surface() {
            self.wayland.scale = f64::from(factor);
            self.changed();
        }
    }

    fn transform_changed(&mut self, _: &Connection, _: &Hand, _: &WlSurface, _: Transform) {}
    fn frame(&mut self, _: &Connection, _: &Hand, _: &WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &Hand, _: &WlSurface, _: &WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &Hand, _: &WlSurface, _: &WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.wayland.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &Hand, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &Hand, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &Hand, _: WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.wayland.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.wayland.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
delegate_dispatch2!(App);
