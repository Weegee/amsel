// SPDX-License-Identifier: GPL-3.0-or-later
//! The little of EGL and OpenGL ES 2 it takes to turn, cut and scale a camera picture on the way to
//! the encoder and to the screen. The picture never leaves the graphics memory.

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, ensure};
use ndk::hardware_buffer::HardwareBuffer;
use ndk::native_window::NativeWindow;

type Handle = *mut c_void;

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetDisplay(native: Handle) -> Handle;
    fn eglInitialize(display: Handle, major: *mut c_int, minor: *mut c_int) -> c_uint;
    fn eglChooseConfig(
        d: Handle,
        wanted: *const c_int,
        out: *mut Handle,
        size: c_int,
        n: *mut c_int,
    ) -> c_uint;
    fn eglCreateContext(display: Handle, config: Handle, share: Handle, wanted: *const c_int) -> Handle;
    fn eglDestroyContext(display: Handle, context: Handle) -> c_uint;
    fn eglCreateWindowSurface(
        display: Handle,
        config: Handle,
        window: Handle,
        wanted: *const c_int,
    ) -> Handle;
    fn eglCreatePbufferSurface(display: Handle, config: Handle, wanted: *const c_int) -> Handle;
    fn eglDestroySurface(display: Handle, surface: Handle) -> c_uint;
    fn eglMakeCurrent(display: Handle, draw: Handle, read: Handle, context: Handle) -> c_uint;
    fn eglSwapInterval(display: Handle, interval: c_int) -> c_uint;
    fn eglSwapBuffers(display: Handle, surface: Handle) -> c_uint;
    fn eglQuerySurface(display: Handle, surface: Handle, what: c_int, value: *mut c_int) -> c_uint;
    fn eglGetProcAddress(name: *const c_char) -> Handle;
    fn eglGetError() -> c_int;
}

#[link(name = "GLESv2")]
unsafe extern "C" {
    fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    fn glClear(mask: c_uint);
    fn glEnable(what: c_uint);
    fn glDisable(what: c_uint);
    fn glScissor(x: c_int, y: c_int, w: c_int, h: c_int);
    fn glViewport(x: c_int, y: c_int, w: c_int, h: c_int);
    fn glCreateShader(kind: c_uint) -> c_uint;
    fn glShaderSource(shader: c_uint, count: c_int, text: *const *const c_char, length: *const c_int);
    fn glCompileShader(shader: c_uint);
    fn glCreateProgram() -> c_uint;
    fn glAttachShader(program: c_uint, shader: c_uint);
    fn glBindAttribLocation(program: c_uint, index: c_uint, name: *const c_char);
    fn glLinkProgram(program: c_uint);
    fn glGetProgramiv(program: c_uint, what: c_uint, value: *mut c_int);
    fn glUseProgram(program: c_uint);
    fn glGenTextures(count: c_int, out: *mut c_uint);
    fn glBindTexture(target: c_uint, texture: c_uint);
    fn glTexParameteri(target: c_uint, what: c_uint, value: c_int);
    fn glEnableVertexAttribArray(index: c_uint);
    fn glVertexAttribPointer(
        i: c_uint,
        size: c_int,
        kind: c_uint,
        norm: u8,
        stride: c_int,
        data: *const c_void,
    );
    fn glDrawArrays(mode: c_uint, first: c_int, count: c_int);
}

const WIDTH: c_int = 0x3057;
const HEIGHT: c_int = 0x3056;
const NONE: c_int = 0x3038;
const COLOR_BUFFER: c_uint = 0x4000;
const SCISSOR: c_uint = 0x0C11;
const FLOAT: c_uint = 0x1406;
const STRIP: c_uint = 5;
const EXTERNAL: c_uint = 0x8D65;

const VERTEX: &CStr = c"attribute vec2 at; attribute vec2 from; varying vec2 v;
void main() { v = from; gl_Position = vec4(at, 0.0, 1.0); }";
const FRAGMENT: &CStr = c"#extension GL_OES_EGL_image_external : require
precision mediump float; uniform samplerExternalOES picture; varying vec2 v;
void main() { gl_FragColor = texture2D(picture, v); }";

type ClientBuffer = unsafe extern "C" fn(*const c_void) -> Handle;
type CreateImage = unsafe extern "C" fn(Handle, Handle, c_uint, Handle, *const c_int) -> Handle;
type DestroyImage = unsafe extern "C" fn(Handle, Handle) -> c_uint;
type ImageTarget = unsafe extern "C" fn(c_uint, Handle);
type PresentationTime = unsafe extern "C" fn(Handle, Handle, i64) -> c_uint;

/// One context, for the thread it was made on.
pub struct Gl {
    display: Handle,
    config: Handle,
    context: Handle,
    /// Current when there is no window.
    nothing: Handle,
    client_buffer: ClientBuffer,
    create_image: CreateImage,
    destroy_image: DestroyImage,
    image_target: ImageTarget,
    presentation_time: PresentationTime,
}

/// A window to draw into: the encoder's or one on the screen.
pub struct Target {
    surface: Handle,
    _window: NativeWindow,
}

/// How a camera picture gets into a target.
#[derive(Clone, Copy)]
pub struct Fit {
    /// Clockwise turn in degrees which makes the picture upright.
    pub turn: i32,
    /// As in a mirror, for the own picture.
    pub mirror: bool,
}

fn error(what: &'static str) -> impl Fn() -> String {
    // SAFETY: may be called at any time.
    move || format!("{what}: EGL {:#x}", unsafe { eglGetError() })
}

fn address(name: &CStr) -> Result<Handle> {
    // SAFETY: the name ends with a zero.
    let address = unsafe { eglGetProcAddress(name.as_ptr()) };
    ensure!(!address.is_null(), "EGL has no {name:?}");
    Ok(address)
}

impl Gl {
    pub fn new() -> Result<Self> {
        // Colour with 8 bits each, OpenGL ES 2, and a surface the encoder takes.
        let wanted = [0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3040, 4, 0x3142, 1, 0x3033, 5, NONE];
        // SAFETY: every list ends with NONE, and every result is checked before it is used.
        unsafe {
            let display = eglGetDisplay(null_mut());
            ensure!(eglInitialize(display, null_mut(), null_mut()) != 0, error("display")());
            let (mut config, mut count) = (null_mut(), 0);
            let found = eglChooseConfig(display, wanted.as_ptr(), &mut config, 1, &mut count);
            ensure!(found != 0 && count == 1, error("configuration")());
            let context = eglCreateContext(display, config, null_mut(), [0x3098, 2, NONE].as_ptr());
            ensure!(!context.is_null(), error("context")());
            let nothing = eglCreatePbufferSurface(display, config, [WIDTH, 1, HEIGHT, 1, NONE].as_ptr());
            ensure!(!nothing.is_null(), error("surface")());
            ensure!(eglMakeCurrent(display, nothing, nothing, context) != 0, error("context")());
            let gl = Gl {
                display,
                config,
                context,
                nothing,
                client_buffer: std::mem::transmute::<Handle, ClientBuffer>(address(
                    c"eglGetNativeClientBufferANDROID",
                )?),
                create_image: std::mem::transmute::<Handle, CreateImage>(address(c"eglCreateImageKHR")?),
                destroy_image: std::mem::transmute::<Handle, DestroyImage>(address(c"eglDestroyImageKHR")?),
                image_target: std::mem::transmute::<Handle, ImageTarget>(address(
                    c"glEGLImageTargetTexture2DOES",
                )?),
                presentation_time: std::mem::transmute::<Handle, PresentationTime>(address(
                    c"eglPresentationTimeANDROID",
                )?),
            };
            gl.program()?;
            Ok(gl)
        }
    }

    /// The one program and the one texture stay bound.
    fn program(&self) -> Result<()> {
        // SAFETY: the context is current, and the texts end with a zero.
        unsafe {
            let program = glCreateProgram();
            for (kind, text) in [(0x8B31, VERTEX), (0x8B30, FRAGMENT)] {
                let shader = glCreateShader(kind);
                glShaderSource(shader, 1, &text.as_ptr(), null());
                glCompileShader(shader);
                glAttachShader(program, shader);
            }
            glBindAttribLocation(program, 0, c"at".as_ptr());
            glBindAttribLocation(program, 1, c"from".as_ptr());
            glLinkProgram(program);
            let mut linked = 0;
            glGetProgramiv(program, 0x8B82, &mut linked);
            ensure!(linked != 0, "the program for the camera picture");
            glUseProgram(program);
            let mut texture = 0;
            glGenTextures(1, &mut texture);
            glBindTexture(EXTERNAL, texture);
            // Linear, and nothing beyond the edge.
            for (what, value) in [(0x2801, 0x2601), (0x2800, 0x2601), (0x2802, 0x812F), (0x2803, 0x812F)] {
                glTexParameteri(EXTERNAL, what, value);
            }
            glEnableVertexAttribArray(0);
            glEnableVertexAttribArray(1);
        }
        Ok(())
    }

    pub fn target(&self, window: NativeWindow) -> Result<Target> {
        // SAFETY: the window is held as long as the surface.
        let surface = unsafe {
            eglCreateWindowSurface(self.display, self.config, window.ptr().as_ptr().cast(), [NONE].as_ptr())
        };
        ensure!(!surface.is_null(), error("window")());
        Ok(Target { surface, _window: window })
    }

    pub fn drop_target(&self, target: Target) {
        // SAFETY: the surface is not current afterwards and never used again.
        unsafe {
            eglMakeCurrent(self.display, self.nothing, self.nothing, self.context);
            eglDestroySurface(self.display, target.surface);
        }
    }

    /// Makes the target current and gives its size.
    fn begin(&self, target: &Target) -> Result<(i32, i32)> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: surface and context are alive.
        unsafe {
            let current = eglMakeCurrent(self.display, target.surface, target.surface, self.context);
            ensure!(current != 0, error("window")());
            // The camera sets the pace, not the screen.
            eglSwapInterval(self.display, 0);
            eglQuerySurface(self.display, target.surface, WIDTH, &mut width);
            eglQuerySurface(self.display, target.surface, HEIGHT, &mut height);
            glViewport(0, 0, width, height);
        }
        ensure!(width > 0 && height > 0, "a window without a size");
        Ok((width, height))
    }

    fn end(&self, target: &Target, pts: u64) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            (self.presentation_time)(self.display, target.surface, pts as i64);
            ensure!(eglSwapBuffers(self.display, target.surface) != 0, error("window")());
        }
        Ok(())
    }

    /// Black, or the test picture number `n`: a bright square on its way over a green ground.
    pub fn draw_test(&self, target: &Target, n: Option<u64>, pts: u64) -> Result<()> {
        let (width, height) = self.begin(target)?;
        // SAFETY: a target is current.
        unsafe {
            let ground = if n.is_some() { 0.5 } else { 0.0 };
            glClearColor(0.0, ground, 0.0, 1.0);
            glClear(COLOR_BUFFER);
            if let Some(n) = n {
                let side = width.min(height) / 5;
                let along = |room: i32, step: u64| {
                    let at = (n * step % (2 * room.max(1) as u64)) as i32;
                    if at < room { at } else { 2 * room - at }
                };
                glEnable(SCISSOR);
                glScissor(along(width - side, 5), along(height - side, 7), side, side);
                glClearColor(0.9, 1.0, 0.4, 1.0);
                glClear(COLOR_BUFFER);
                glDisable(SCISSOR);
            }
        }
        self.end(target, pts)
    }

    /// The camera picture, upright and filling the target; what does not fit is cut off.
    pub fn draw(
        &self,
        target: &Target,
        picture: &HardwareBuffer,
        (w, h): (i32, i32),
        fit: Fit,
        pts: u64,
    ) -> Result<()> {
        let (width, height) = self.begin(target)?;
        let corners = corners(fit, (w as f32, h as f32), (width as f32, height as f32));
        // SAFETY: the buffer is held by the caller; the image is gone before this returns, while
        // the texture keeps what it shows. The arrays live until the drawing call has read them.
        unsafe {
            let buffer = (self.client_buffer)(picture.as_ptr().cast());
            let image = (self.create_image)(self.display, null_mut(), 0x3140, buffer, null());
            ensure!(!image.is_null(), error("camera picture")());
            (self.image_target)(EXTERNAL, image);
            let at: [f32; 8] = [-1.0, 1.0, 1.0, 1.0, -1.0, -1.0, 1.0, -1.0];
            glVertexAttribPointer(0, 2, FLOAT, 0, 0, at.as_ptr().cast());
            glVertexAttribPointer(1, 2, FLOAT, 0, 0, corners.as_ptr().cast());
            glDrawArrays(STRIP, 0, 4);
            (self.destroy_image)(self.display, image);
        }
        self.end(target, pts).context("camera picture")
    }
}

/// Where in the camera picture the corners of the target come from: top left, top right, bottom
/// left, bottom right.
fn corners(fit: Fit, (w, h): (f32, f32), (width, height): (f32, f32)) -> [f32; 8] {
    let (w, h) = if fit.turn % 180 == 0 { (w, h) } else { (h, w) };
    // The part of the upright picture which has the shape of the target.
    let (wide, high) = ((width * h / (height * w)).min(1.0), (height * w / (width * h)).min(1.0));
    let mut out = [0.0; 8];
    for (i, (u, v)) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
        let u = if fit.mirror { 1.0 - u } else { u };
        let (u, v) = (0.5 + (u - 0.5) * wide, 0.5 + (v - 0.5) * high);
        let (s, t) = match fit.turn {
            90 => (v, 1.0 - u),
            180 => (1.0 - u, 1.0 - v),
            270 => (1.0 - v, u),
            _ => (u, v),
        };
        (out[2 * i], out[2 * i + 1]) = (s, t);
    }
    out
}

impl Drop for Gl {
    fn drop(&mut self) {
        // SAFETY: nothing of this context is used afterwards.
        unsafe {
            eglMakeCurrent(self.display, null_mut(), null_mut(), null_mut());
            eglDestroySurface(self.display, self.nothing);
            eglDestroyContext(self.display, self.context);
        }
    }
}
