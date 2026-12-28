// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera: Camera2 of the NDK into a queue of pictures in the graphics memory.

use std::ffi::{CString, c_int, c_void};
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use amsel_core::media::NoCamera;
use anyhow::Result;
use ndk::hardware_buffer::HardwareBufferUsage;
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use ndk::native_window::NativeWindow;
use ndk_sys as sys;

/// Pictures in the queue: one being filled, one waiting, two being read by the graphics unit.
const PICTURES: i32 = 5;

type Tag = sys::acamera_metadata_tag;

struct Manager(NonNull<sys::ACameraManager>);

impl Drop for Manager {
    fn drop(&mut self) {
        // SAFETY: made by ACameraManager_create.
        unsafe { sys::ACameraManager_delete(self.0.as_ptr()) }
    }
}

/// What the system says about a camera.
struct Traits(NonNull<sys::ACameraMetadata>);

impl Traits {
    fn numbers(&self, tag: Tag) -> Vec<i32> {
        // SAFETY: the entry points into the metadata, which outlive this function; the kind of
        // the values is looked at before they are read.
        unsafe {
            let mut entry = std::mem::zeroed::<sys::ACameraMetadata_const_entry>();
            let status = sys::ACameraMetadata_getConstEntry(self.0.as_ptr(), tag.0, &mut entry);
            if status != sys::camera_status_t::ACAMERA_OK || entry.count == 0 {
                return Vec::new();
            }
            let count = entry.count as usize;
            match entry.type_ {
                0 => std::slice::from_raw_parts(entry.data.u8_, count).iter().map(|&b| b.into()).collect(),
                1 => std::slice::from_raw_parts(entry.data.i32_, count).to_vec(),
                _ => Vec::new(),
            }
        }
    }
}

impl Drop for Traits {
    fn drop(&mut self) {
        // SAFETY: made by ACameraManager_getCameraCharacteristics.
        unsafe { sys::ACameraMetadata_free(self.0.as_ptr()) }
    }
}

/// An open camera which delivers pictures. The fields are dropped by hand, in order.
pub struct Camera {
    session: *mut sys::ACameraCaptureSession,
    device: *mut sys::ACameraDevice,
    request: *mut sys::ACaptureRequest,
    target: *mut sys::ACameraOutputTarget,
    outputs: *mut sys::ACaptureSessionOutputContainer,
    output: *mut sys::ACaptureSessionOutput,
    /// Clockwise turn in degrees which makes its pictures upright on an upright phone.
    orientation: i32,
    front: bool,
    size: (i32, i32),
    /// The one before is kept until the graphics unit is certainly done with it.
    last: [Option<Image>; 2],
    reader: ImageReader,
    /// Set when the camera is taken away; the callbacks point to it.
    lost: Arc<AtomicBool>,
    _window: NativeWindow,
    _manager: Manager,
}

unsafe extern "C" fn gone(context: *mut c_void, _: *mut sys::ACameraDevice) {
    // SAFETY: the flag lives as long as the camera, which is closed before it goes.
    unsafe { &*context.cast::<AtomicBool>() }.store(true, Relaxed);
}

unsafe extern "C" fn broken(context: *mut c_void, device: *mut sys::ACameraDevice, _: c_int) {
    // SAFETY: as above.
    unsafe { gone(context, device) }
}

unsafe extern "C" fn nothing(_: *mut c_void, _: *mut sys::ACameraCaptureSession) {}

fn sure(status: sys::camera_status_t) -> Result<()> {
    if status == sys::camera_status_t::ACAMERA_OK { Ok(()) } else { Err(NoCamera.into()) }
}

/// The smallest picture which fills `wanted`, and a wide one if there is a choice: each entry of
/// the list has format, width, height and whether it is for input.
fn choose_size(list: &[i32], (w, h): (i32, i32)) -> Option<(i32, i32)> {
    let private = i32::from(ImageFormat::PRIVATE);
    let sizes = list.chunks_exact(4).filter(|c| c[0] == private && c[3] == 0).map(|c| (c[1], c[2]));
    sizes.min_by_key(|&(a, b)| {
        let small = a < w || b < h;
        let shape = (i64::from(a) * i64::from(h) - i64::from(b) * i64::from(w)).abs() * 100
            / (i64::from(b) * i64::from(w)).max(1);
        let area = i64::from(a) * i64::from(b);
        // Of those which are too small the largest.
        (small, shape > 2, if small { -area } else { area })
    })
}

/// The steadiest range which reaches 30 pictures per second, but may be slower in the dark.
fn choose_rate(list: &[i32]) -> Option<[i32; 2]> {
    let ranges = list.chunks_exact(2).map(|c| [c[0], c[1]]).filter(|r| r[1] <= 30);
    ranges.max_by_key(|r| (r[1], r[0] < 30, r[0]))
}

impl Camera {
    /// Opens the camera; `picture` is told of each new picture, from another thread.
    pub fn open(id: &str, wanted: (i32, i32), picture: impl Fn() + Send + 'static) -> Result<Self> {
        let id = CString::new(id)?;
        // SAFETY: every pointer handed out is checked through the status before it is used, and
        // what was made is given back by `drop`, also after an error on the way.
        unsafe {
            let manager = Manager(NonNull::new(sys::ACameraManager_create()).ok_or(NoCamera)?);
            let mut traits = null_mut();
            sure(sys::ACameraManager_getCameraCharacteristics(manager.0.as_ptr(), id.as_ptr(), &mut traits))?;
            let traits = Traits(NonNull::new(traits).ok_or(NoCamera)?);
            let sizes = traits.numbers(Tag::ACAMERA_SCALER_AVAILABLE_STREAM_CONFIGURATIONS);
            let size = choose_size(&sizes, wanted).ok_or(NoCamera)?;
            let front =
                i32::try_from(sys::acamera_metadata_enum_acamera_lens_facing::ACAMERA_LENS_FACING_FRONT.0)?;
            let front = traits.numbers(Tag::ACAMERA_LENS_FACING) == [front];
            let orientation = traits.numbers(Tag::ACAMERA_SENSOR_ORIENTATION).first().copied().unwrap_or(0);

            let usage = HardwareBufferUsage::GPU_SAMPLED_IMAGE;
            let mut reader =
                ImageReader::new_with_usage(size.0, size.1, ImageFormat::PRIVATE, usage, PICTURES)?;
            reader.set_image_listener(Box::new(move |_| picture()))?;
            let window = reader.window()?;
            let native = window.ptr().as_ptr();

            let lost = Arc::new(AtomicBool::new(false));
            let mut camera = Camera {
                session: null_mut(),
                device: null_mut(),
                request: null_mut(),
                target: null_mut(),
                outputs: null_mut(),
                output: null_mut(),
                orientation,
                front,
                size,
                last: [None, None],
                reader,
                lost,
                _window: window,
                _manager: manager,
            };
            let context = Arc::as_ptr(&camera.lost).cast_mut().cast();
            let mut told = sys::ACameraDevice_StateCallbacks {
                context,
                onDisconnected: Some(gone),
                onError: Some(broken),
            };
            let manager = camera._manager.0.as_ptr();
            sure(sys::ACameraManager_openCamera(manager, id.as_ptr(), &mut told, &mut camera.device))?;
            let template = sys::ACameraDevice_request_template::TEMPLATE_RECORD;
            sure(sys::ACameraDevice_createCaptureRequest(camera.device, template, &mut camera.request))?;
            sure(sys::ACameraOutputTarget_create(native, &mut camera.target))?;
            sure(sys::ACaptureRequest_addTarget(camera.request, camera.target))?;
            if let Some(rate) =
                choose_rate(&traits.numbers(Tag::ACAMERA_CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES))
            {
                let tag = Tag::ACAMERA_CONTROL_AE_TARGET_FPS_RANGE.0;
                sure(sys::ACaptureRequest_setEntry_i32(camera.request, tag, 2, rate.as_ptr()))?;
            }
            sure(sys::ACaptureSessionOutputContainer_create(&mut camera.outputs))?;
            sure(sys::ACaptureSessionOutput_create(native, &mut camera.output))?;
            sure(sys::ACaptureSessionOutputContainer_add(camera.outputs, camera.output))?;
            let states = sys::ACameraCaptureSession_stateCallbacks {
                context: null_mut(),
                onClosed: Some(nothing),
                onReady: Some(nothing),
                onActive: Some(nothing),
            };
            let session = &mut camera.session;
            sure(sys::ACameraDevice_createCaptureSession(camera.device, camera.outputs, &states, session))?;
            let mut requests = [camera.request];
            sure(sys::ACameraCaptureSession_setRepeatingRequest(
                camera.session,
                null_mut(),
                1,
                requests.as_mut_ptr(),
                null_mut(),
            ))?;
            Ok(camera)
        }
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Relaxed)
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    pub fn front(&self) -> bool {
        self.front
    }

    /// Clockwise turn which makes the picture upright while the screen is turned by `screen`
    /// degrees, as `Display.getRotation` counts.
    pub fn turn(&self, screen: i32) -> i32 {
        let turn = if self.front { self.orientation + screen } else { self.orientation - screen };
        turn.rem_euclid(360)
    }

    /// The newest picture, if there is one which was not taken yet.
    pub fn picture(&mut self) -> Option<&Image> {
        let AcquireResult::Image(image) = self.reader.acquire_latest_image().ok()? else { return None };
        self.last.swap(0, 1);
        self.last[0] = Some(image);
        self.last[0].as_ref()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: each was made by its counterpart or is null. Closing the device waits for its
        // callbacks, so nothing points to `lost` afterwards.
        unsafe {
            if !self.session.is_null() {
                sys::ACameraCaptureSession_close(self.session);
            }
            if !self.device.is_null() {
                sys::ACameraDevice_close(self.device);
            }
            if !self.request.is_null() {
                sys::ACaptureRequest_free(self.request);
            }
            if !self.target.is_null() {
                sys::ACameraOutputTarget_free(self.target);
            }
            if !self.outputs.is_null() {
                sys::ACaptureSessionOutputContainer_free(self.outputs);
            }
            if !self.output.is_null() {
                sys::ACaptureSessionOutput_free(self.output);
            }
        }
        // Before the reader they belong to.
        self.last = [None, None];
    }
}
