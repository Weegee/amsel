// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures on surfaces of their own above or below a window, which the compositor puts together.
//! Both trial windows use this; neither ever draws the guest's picture itself.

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
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};

use super::common::Notice;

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
    place: wl_subsurface::WlSubsurface,
    viewport: WpViewport,
    /// Buffers of the last size, used again once the compositor is done with them.
    buffers: Vec<Buffer>,
    size: (i32, i32),
    /// All but an edge this wide hides what lies below, which the compositor then leaves out.
    solid: Option<i32>,
}

pub struct Layers {
    connection: Connection,
    queue: EventQueue<Quiet>,
    quiet: Quiet,
    compositor: wl_compositor::WlCompositor,
    subcompositor: wl_subcompositor::WlSubcompositor,
    viewporter: WpViewporter,
    idle: Option<ZwpIdleInhibitManagerV1>,
    pool: SlotPool,
    parent: wl_surface::WlSurface,
    above: bool,
}

impl Layers {
    /// With `above` every new layer lies over the window and the ones before, else directly below
    /// the window and so over the ones before as well.
    pub fn new(connection: Connection, parent: wl_surface::WlSurface, above: bool) -> Result<Self> {
        let (globals, queue) = registry_queue_init::<Quiet>(&connection)?;
        let hand = queue.handle();
        let shm = Shm::bind(&globals, &hand)?;
        Ok(Layers {
            compositor: globals.bind(&hand, 4..=6, ())?,
            subcompositor: globals.bind(&hand, 1..=1, ())?,
            viewporter: globals.bind(&hand, 1..=1, ())?,
            idle: globals.bind(&hand, 1..=1, ()).ok(),
            pool: SlotPool::new(1 << 20, &shm)?,
            quiet: Quiet(shm),
            connection,
            queue,
            parent,
            above,
        })
    }

    pub fn layer(&self, solid: Option<i32>) -> Layer {
        let hand = self.queue.handle();
        let surface = self.compositor.create_surface(&hand, ());
        let place = self.subcompositor.get_subsurface(&surface, &self.parent, &hand, ());
        place.set_desync();
        if !self.above {
            place.place_below(&self.parent);
        }
        // Pointer and keys belong to the window.
        let nothing = self.compositor.create_region(&hand, ());
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        let viewport = self.viewporter.get_viewport(&surface, &hand, ());
        Layer { surface, place, viewport, buffers: Vec::new(), size: (0, 0), solid }
    }

    /// Moves a layer; it takes effect with the next commit of the window.
    pub fn place(&self, layer: &Layer, x: i32, y: i32) {
        layer.place.set_position(x, y);
    }

    /// Shows what `draw` makes of `width` by `height` pixels (BGRA, premultiplied, cleared) over
    /// `on_screen`. `part` is the part of the pixels to show, all of them without it.
    pub fn show(
        &mut self,
        layer: &mut Layer,
        (width, height): (i32, i32),
        on_screen: (i32, i32),
        part: Option<(f64, f64, f64, f64)>,
        draw: impl FnOnce(&mut [u8]),
    ) -> Result<()> {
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
        if let Some((x, y, w, h)) = part {
            layer.viewport.set_source(x, y, w, h);
        }
        layer.viewport.set_destination(on_screen.0, on_screen.1);
        if let Some(edge) = layer.solid {
            let region = self.compositor.create_region(&self.queue.handle(), ());
            region.add(edge, edge, on_screen.0 - 2 * edge, on_screen.1 - 2 * edge);
            layer.surface.set_opaque_region(Some(&region));
            region.destroy();
        }
        layer.surface.damage_buffer(0, 0, width, height);
        layer.surface.commit();
        Ok(())
    }

    pub fn hide(&self, layer: &Layer) {
        layer.surface.attach(None, 0, 0);
        layer.surface.commit();
    }

    /// Keeps the screen awake for as long as the window is there.
    pub fn stay_awake(&self) {
        if let Some(idle) = &self.idle {
            idle.create_inhibitor(&self.parent, &self.queue.handle(), ());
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

/// The guest's picture and the dark, blurred copy of it which fills the bars.
pub struct Video {
    pub sink: gst::Element,
    overlay: gstreamer_video::VideoOverlay,
    backdrop: Layer,
    host: Layer,
    window: (i32, i32),
    drawn: Option<(i32, i32, i32, i32)>,
}

impl Video {
    pub fn new(layers: &mut Layers, tell: impl Fn(Notice) + Send + Sync + 'static) -> Result<Self> {
        let backdrop = layers.layer(Some(0));
        let host = layers.layer(None);
        // Once a second a tiny copy is made on the GPU; between that this branch costs nothing.
        let sink = gst::parse::bin_from_description(
            "tee name=both ! waylandsink name=show-sink sync=false async=false \
             both. ! videorate drop-only=true max-rate=1 ! vapostproc \
             ! video/x-raw,format=BGRA,width=96,height=96,pixel-aspect-ratio=1/1 \
             ! appsink name=show-small sync=false async=false max-buffers=1 drop=true",
            true,
        )?;
        let small = sink.by_name("show-small").and_downcast::<gst_app::AppSink>().context("appsink")?;
        small.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let map = sample.buffer().and_then(|b| b.map_readable().ok());
                    if let Some(map) = map.filter(|m| m.len() == 96 * 96 * 4) {
                        tell(Notice::Small(map.to_vec(), 96, 96));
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
        Ok(Video { sink: sink.upcast(), overlay, backdrop, host, window: (0, 0), drawn: None })
    }

    pub fn resize(&mut self, layers: &mut Layers, window: (i32, i32)) -> Result<()> {
        self.window = window;
        // The sink refuses a picture without a place; the right one follows with the first picture.
        if self.drawn.take().is_none() {
            let _ = self.overlay.set_render_rectangle(0, 0, window.0, window.1);
        }
        // Something has to be on the surface for the picture on it to be seen.
        layers.show(&mut self.host, (1, 1), (1, 1), None, |_| {})?;
        self.fit(layers);
        Ok(())
    }

    /// Puts the picture into the middle, as large as it fits. Cheap if nothing has changed.
    pub fn fit(&mut self, layers: &mut Layers) {
        let caps = self.sink.static_pad("sink").and_then(|p| p.current_caps());
        let side = |name| caps.as_ref().and_then(|c| c.structure(0)?.get::<i32>(name).ok());
        let (Some(w), Some(h)) = (side("width"), side("height")) else { return };
        let (width, height) = self.window;
        let scale = (f64::from(width) / f64::from(w)).min(f64::from(height) / f64::from(h));
        let to = ((f64::from(w) * scale).round() as i32, (f64::from(h) * scale).round() as i32);
        let place = ((width - to.0) / 2, (height - to.1) / 2, to.0, to.1);
        if self.drawn == Some(place) || to.0 < 1 || to.1 < 1 {
            return;
        }
        self.drawn = Some(place);
        let _ = self.overlay.set_render_rectangle(place.0, place.1, place.2, place.3);
        self.host.surface.commit();
        layers.done();
    }

    /// Fills the bars with the small copy, blurred and dark.
    pub fn paint_backdrop(&mut self, layers: &mut Layers, small: &[u8], (w, h): (i32, i32)) -> Result<()> {
        let mut from: Vec<u32> =
            small.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).map(u32::from).collect();
        // Three times a mean of seven is close to a soft blur.
        let (across, down) = (w as usize, h as usize);
        for _ in 0..3 {
            for (step, count, line, lines) in [(3, across, across * 3, down), (across * 3, down, 3, across)] {
                let old = from.clone();
                for at in 0..lines {
                    for n in 0..count {
                        for c in 0..3 {
                            let sum: u32 = (0..7)
                                .map(|d| old[at * line + (n + d).saturating_sub(3).min(count - 1) * step + c])
                                .sum();
                            from[at * line + n * step + c] = sum / 7;
                        }
                    }
                }
            }
        }
        // The copy is square; the picture's own shape decides which part covers the window.
        let shape = self.drawn.map_or(1.0, |(_, _, w, h)| f64::from(w) / f64::from(h));
        let screen = f64::from(self.window.0) / f64::from(self.window.1.max(1));
        let (part_w, part_h) = if shape < screen { (1.0, shape / screen) } else { (screen / shape, 1.0) };
        let (pw, ph) = (f64::from(w) * part_w, f64::from(h) * part_h);
        let part = ((f64::from(w) - pw) / 2.0, (f64::from(h) - ph) / 2.0, pw, ph);
        layers.show(&mut self.backdrop, (w, h), self.window, Some(part), |to| {
            for (to, from) in to.chunks_exact_mut(4).zip(from.chunks_exact(3)) {
                let dark = |v: u32| (v * 115 / 255) as u8;
                to.copy_from_slice(&[dark(from[0]), dark(from[1]), dark(from[2]), 255]);
            }
        })
    }
}
