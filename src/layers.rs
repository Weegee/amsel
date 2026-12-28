// SPDX-License-Identifier: GPL-3.0-or-later
//! The surfaces above the window, which the compositor puts together: one for each part of a view,
//! and one for the picture of the guest, which never passes through here.

use anyhow::{Context, Result};
use gstreamer as gst;
use gstreamer::glib::{self, translate::ToGlibPtr};
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video::prelude::*;
use smithay_client_toolkit::shm::{
    Shm, ShmHandler,
    slot::{Buffer, SlotPool},
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_compositor, wl_shm, wl_subcompositor, wl_subsurface, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};

use crate::media::MissingElement;
use crate::paint::Rect;
use crate::view::contain;

/// None of the events here matters: sizes come from the window, buffers look after themselves.
struct Quiet(Shm);

impl ShmHandler for Quiet {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.0
    }
}

impl<I: Proxy, U> Dispatch<I, U> for Quiet {
    fn event(_: &mut Self, _: &I, _: I::Event, _: &U, _: &Connection, _: &QueueHandle<Self>) {}
}

pub struct Layer {
    surface: wl_surface::WlSurface,
    /// None for the window itself.
    place: Option<wl_subsurface::WlSubsurface>,
    viewport: WpViewport,
    /// Buffers of the last size, used again once the compositor is done with them.
    buffers: Vec<Buffer>,
    size: (i32, i32),
}

/// How the pixels of a layer lie on the screen.
#[derive(Clone, Copy)]
pub struct Spread {
    /// Width and height of the buffer.
    pub pixels: (i32, i32),
    /// Width and height in the units of the window.
    pub on_screen: (i32, i32),
    /// The part of the pixels to show, all of them without it.
    pub part: Option<(f64, f64, f64, f64)>,
    /// All but an edge this wide hides what lies below, which the compositor then leaves out.
    pub solid: Option<i32>,
}

pub struct Layers {
    connection: Connection,
    queue: EventQueue<Quiet>,
    quiet: Quiet,
    compositor: wl_compositor::WlCompositor,
    subcompositor: wl_subcompositor::WlSubcompositor,
    viewporter: WpViewporter,
    idle: Option<ZwpIdleInhibitManagerV1>,
    awake: Option<ZwpIdleInhibitorV1>,
    pool: SlotPool,
    parent: wl_surface::WlSurface,
}

impl Layers {
    pub fn new(connection: Connection, parent: wl_surface::WlSurface) -> Result<Self> {
        let (globals, queue) = registry_queue_init::<Quiet>(&connection)?;
        let hand = queue.handle();
        let shm = Shm::bind(&globals, &hand)?;
        Ok(Layers {
            compositor: globals.bind(&hand, 4..=6, ())?,
            subcompositor: globals.bind(&hand, 1..=1, ())?,
            viewporter: globals.bind(&hand, 1..=1, ())?,
            idle: globals.bind(&hand, 1..=1, ()).ok(),
            awake: None,
            pool: SlotPool::new(1 << 20, &shm)?,
            quiet: Quiet(shm),
            connection,
            queue,
            parent,
        })
    }

    /// The window itself.
    pub fn window(&self) -> Layer {
        let surface = self.parent.clone();
        let viewport = self.viewporter.get_viewport(&surface, &self.queue.handle(), ());
        Layer { surface, place: None, viewport, buffers: Vec::new(), size: (0, 0) }
    }

    /// A new layer over the window and over the layers before.
    pub fn layer(&self) -> Layer {
        let hand = self.queue.handle();
        let surface = self.compositor.create_surface(&hand, ());
        let place = self.subcompositor.get_subsurface(&surface, &self.parent, &hand, ());
        place.set_desync();
        // Pointer and keys belong to the window.
        let nothing = self.compositor.create_region(&hand, ());
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        let viewport = self.viewporter.get_viewport(&surface, &hand, ());
        Layer { surface, place: Some(place), viewport, buffers: Vec::new(), size: (0, 0) }
    }

    /// Moves a layer; it takes effect with the next commit of the window.
    pub fn place(&self, layer: &Layer, x: i32, y: i32) {
        if let Some(place) = &layer.place {
            place.set_position(x, y);
        }
    }

    /// Puts a layer right above or below another one, with the next commit of the window.
    pub fn restack(&self, layer: &Layer, above: bool, other: &Layer) {
        match &layer.place {
            Some(place) if above => place.place_above(&other.surface),
            Some(place) => place.place_below(&other.surface),
            None => {}
        }
    }

    /// Shows what `draw` makes of the pixels: BGRA, premultiplied, cleared.
    pub fn show(&mut self, layer: &mut Layer, spread: Spread, draw: impl FnOnce(&mut [u8])) -> Result<()> {
        let Spread { pixels: (width, height), on_screen, part, solid } = spread;
        if layer.size != (width, height) {
            layer.buffers.clear();
            layer.size = (width, height);
        }
        let free = layer.buffers.iter().position(|buffer| buffer.canvas(&mut self.pool).is_some());
        let at = match free {
            Some(at) => at,
            None => {
                let format = wl_shm::Format::Argb8888;
                layer.buffers.push(self.pool.create_buffer(width, height, width * 4, format)?.0);
                layer.buffers.len() - 1
            }
        };
        let buffer = &layer.buffers[at];
        let pixels = buffer.canvas(&mut self.pool).context("buffer")?;
        pixels.fill(0);
        draw(pixels);
        buffer.attach_to(&layer.surface)?;
        let (x, y, w, h) = part.unwrap_or((-1.0, -1.0, -1.0, -1.0));
        layer.viewport.set_source(x, y, w, h);
        layer.viewport.set_destination(on_screen.0, on_screen.1);
        let region = self.compositor.create_region(&self.queue.handle(), ());
        if let Some(edge) = solid {
            region.add(edge, edge, on_screen.0 - 2 * edge, on_screen.1 - 2 * edge);
        }
        layer.surface.set_opaque_region(Some(&region));
        region.destroy();
        layer.surface.damage_buffer(0, 0, width, height);
        layer.surface.commit();
        Ok(())
    }

    /// Takes a layer off the screen and gives its memory back.
    pub fn hide(&self, layer: &mut Layer) {
        layer.surface.attach(None, 0, 0);
        layer.surface.commit();
        layer.buffers.clear();
        layer.size = (0, 0);
    }

    /// Keeps the screen awake, or no longer.
    pub fn stay_awake(&mut self, awake: bool) {
        if let Some(old) = self.awake.take() {
            old.destroy();
        }
        if awake {
            let hand = self.queue.handle();
            self.awake = self.idle.as_ref().map(|idle| idle.create_inhibitor(&self.parent, &hand, ()));
        }
    }

    /// Makes positions count and hands everything to the compositor.
    pub fn done(&mut self) {
        self.parent.commit();
        self.pump();
    }

    pub fn pump(&mut self) {
        let _ = self.queue.dispatch_pending(&mut self.quiet);
        let _ = self.connection.flush();
    }
}

/// The own picture: RGBA in, rounded with a light border out.
pub fn rounded(from: &[u8], (w, h): (i32, i32), to: &mut [u8], (width, height): (i32, i32)) {
    const RADIUS: f32 = 12.0;
    const BORDER: f32 = 2.0;
    let (half_w, half_h) = (width as f32 / 2.0, height as f32 / 2.0);
    let edge = ((width - w) / 2, (height - h) / 2);
    for (y, row) in (0..height).zip(to.chunks_exact_mut(width as usize * 4)) {
        let from_y = (y - edge.1).clamp(0, h - 1);
        // Away from the corners and the border the pixels only change their order.
        let plain = if (12..height - 12).contains(&y) { 2..width - 2 } else { 12..width - 12 };
        if (2..height - 2).contains(&y) {
            let first = ((from_y * w + plain.start - edge.0) * 4) as usize;
            let inner = &mut row[plain.start as usize * 4..plain.end as usize * 4];
            for (out, p) in inner.chunks_exact_mut(4).zip(from[first..].chunks_exact(4)) {
                out.copy_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
        for (x, out) in (0..width).zip(row.chunks_exact_mut(4)) {
            if plain.contains(&x) && (2..height - 2).contains(&y) {
                continue;
            }
            let at = ((from_y * w + (x - edge.0).clamp(0, w - 1)) * 4) as usize;
            let (r, g, b) = (from[at], from[at + 1], from[at + 2]);
            let dx = ((x as f32 + 0.5 - half_w).abs() - (half_w - RADIUS)).max(0.0);
            let dy = ((y as f32 + 0.5 - half_h).abs() - (half_h - RADIUS)).max(0.0);
            let inside = RADIUS - dx.hypot(dy);
            let cover = (inside + 0.5).clamp(0.0, 1.0);
            let border = (BORDER - inside + 0.5).clamp(0.0, 1.0) * 0.55;
            let mix = |c: u8| ((f32::from(c) * (1.0 - border) + 255.0 * border) * cover) as u8;
            out.copy_from_slice(&[mix(b), mix(g), mix(r), (255.0 * cover) as u8]);
        }
    }
}

/// Side of the small copy of the picture of the guest.
const SMALL: i32 = 96;

/// The picture of the guest and the dark, blurred copy of it which fills the bars.
pub struct Video {
    pub sink: gst::Element,
    overlay: gstreamer_video::VideoOverlay,
    backdrop: Layer,
    pub host: Layer,
    drawn: Option<Rect>,
    filled: bool,
}

impl Video {
    /// `tell` gets the small copy, BGRA.
    pub fn new(
        layers: &Layers,
        software: bool,
        tell: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Result<Self> {
        for name in ["waylandsink", "videorate"] {
            if gst::ElementFactory::find(name).is_none() {
                let package = if name == "waylandsink" { "gst-plugins-bad" } else { "gst-plugins-base" };
                anyhow::bail!(MissingElement(name, package));
            }
        }
        let backdrop = layers.layer();
        let host = layers.layer();
        // Once a second a tiny copy is made, on the GPU if it can; between that this branch costs
        // nothing.
        let convert = match !software && gst::ElementFactory::find("vapostproc").is_some() {
            true => "vapostproc",
            false => "videoconvertscale",
        };
        let sink = gst::parse::bin_from_description(
            &format!(
                "tee name=show-both ! waylandsink name=show-sink sync=false async=false \
                 show-both. ! videorate drop-only=true max-rate=1 ! {convert} \
                 ! video/x-raw,format=BGRA,width={SMALL},height={SMALL},pixel-aspect-ratio=1/1 \
                 ! appsink name=show-small sync=false async=false max-buffers=1 drop=true"
            ),
            true,
        )?;
        let small = sink.by_name("show-small").and_downcast::<gst_app::AppSink>().context("appsink")?;
        small.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let map = sample.buffer().and_then(|b| b.map_readable().ok());
                    if let Some(map) = map.filter(|m| m.len() == (SMALL * SMALL * 4) as usize) {
                        tell(map.to_vec());
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let show = sink.by_name("show-sink").context("waylandsink")?;
        // The sink draws through our connection onto a surface it puts on `host`.
        let mut context = gst::Context::new("GstWlDisplayHandleContextType", true);
        let display: glib::Pointer = layers.connection.backend().display_ptr().cast();
        let structure = context.get_mut().context("context")?.structure_mut();
        // SAFETY: the structure takes a copy of the value, and libwayland allows its connection to be
        // used from every thread.
        unsafe {
            let value = display.to_value();
            gst::ffi::gst_structure_set_value(
                structure.as_mut_ptr(),
                c"handle".as_ptr(),
                value.to_glib_none().0,
            );
        }
        show.set_context(&context);
        let overlay = show.dynamic_cast::<gstreamer_video::VideoOverlay>().ok().context("overlay")?;
        let hand = host.surface.id().as_ptr() as usize;
        // SAFETY: the surface lives as long as `host`, which lives as long as the sink.
        unsafe { overlay.set_window_handle(hand) };
        // The sink refuses a picture without a place; the right one follows with the first picture.
        let _ = overlay.set_render_rectangle(0, 0, 16, 9);
        Ok(Video { sink: sink.upcast(), overlay, backdrop, host, drawn: None, filled: false })
    }

    /// Width and height of the picture which comes, once there is one.
    pub fn size(&self) -> Option<(i32, i32)> {
        let caps = self.sink.static_pad("sink")?.current_caps()?;
        let shape = caps.structure(0)?;
        Some((shape.get("width").ok()?, shape.get("height").ok()?))
    }

    /// Puts the picture into a place, or takes it away. True if the window has to be committed.
    pub fn put(&mut self, layers: &mut Layers, place: Option<Rect>) -> Result<bool> {
        if self.drawn == place {
            return Ok(false);
        }
        match place {
            Some(at) => {
                if self.drawn.is_none() {
                    // Something has to be on the surface for the picture on it to be seen.
                    let dot = Spread { pixels: (1, 1), on_screen: (1, 1), part: None, solid: None };
                    layers.show(&mut self.host, dot, |_| {})?;
                }
                let (x, y, w, h) = at.whole();
                let _ = self.overlay.set_render_rectangle(x, y, w.max(1), h.max(1));
                self.host.surface.commit();
            }
            None => layers.hide(&mut self.host),
        }
        self.drawn = place;
        Ok(true)
    }

    /// Fills the bars with the small copy, blurred and dark.
    pub fn fill(&mut self, layers: &mut Layers, small: &[u8], window: (i32, i32)) -> Result<()> {
        let from = blurred(small, SMALL as usize);
        // The copy is square; the picture's own shape decides which part covers the window.
        let (w, h) = self.size().unwrap_or((1, 1));
        let shape = f64::from(w) / f64::from(h.max(1));
        let screen = f64::from(window.0) / f64::from(window.1.max(1));
        let (across, down) = if shape < screen { (1.0, shape / screen) } else { (screen / shape, 1.0) };
        let side = f64::from(SMALL);
        let part = (side * (1.0 - across) / 2.0, side * (1.0 - down) / 2.0, side * across, side * down);
        let spread = Spread { pixels: (SMALL, SMALL), on_screen: window, part: Some(part), solid: Some(0) };
        layers.show(&mut self.backdrop, spread, |to| {
            for (to, from) in to.chunks_exact_mut(4).zip(from.chunks_exact(3)) {
                let dark = |v: u32| (v * 115 / 255) as u8;
                to.copy_from_slice(&[dark(from[0]), dark(from[1]), dark(from[2]), 255]);
            }
        })?;
        self.filled = true;
        Ok(())
    }

    /// Nothing beside the picture, until it is filled again.
    pub fn clear(&mut self, layers: &Layers) {
        if std::mem::take(&mut self.filled) {
            layers.hide(&mut self.backdrop);
        }
    }

    /// Whether the picture leaves bars which are worth filling.
    pub fn leaves_bars(&self, window: Rect) -> bool {
        self.size().is_some_and(|size| {
            let at = contain(window, size);
            window.w - at.w > 2.0 || window.h - at.h > 2.0
        })
    }
}

/// Three times a mean of seven, which is close to a soft blur. BGRA in, BGR out.
fn blurred(small: &[u8], side: usize) -> Vec<u32> {
    let mut to: Vec<u32> = small.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).map(u32::from).collect();
    for _ in 0..3 {
        for (step, line) in [(3, side * 3), (side * 3, 3)] {
            let old = to.clone();
            for at in 0..side {
                for n in 0..side {
                    for c in 0..3 {
                        let near = (0..7).map(|d| (n + d).saturating_sub(3).min(side - 1));
                        let sum: u32 = near.map(|n| old[at * line + n * step + c]).sum();
                        to[at * line + n * step + c] = sum / 7;
                    }
                }
            }
        }
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_picture_keeps_its_colours_and_loses_its_corners() {
        let (from, to) = ((320, 180), (324, 184));
        let red: Vec<u8> = [200, 10, 20, 255].repeat(320 * 180);
        let mut out = vec![0; 324 * 184 * 4];
        rounded(&red, from, &mut out, to);
        let at = |x: usize, y: usize| &out[(y * 324 + x) * 4..][..4];
        assert_eq!(at(160, 90), [20, 10, 200, 255]);
        assert_eq!(at(0, 0), [0, 0, 0, 0]);
        assert!(at(0, 90)[0] > 100, "the border is light");
    }

    #[test]
    fn a_blur_keeps_an_even_picture() {
        let out = blurred(&[10, 20, 30, 255].repeat(8 * 8), 8);
        assert_eq!(out, [10, 20, 30].repeat(64));
    }
}
