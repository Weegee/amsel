// SPDX-License-Identifier: GPL-3.0-or-later
//! The library of the Android app: `media::Platform` for a phone, and a thin JNI layer. Kotlin
//! brings the windows and the permissions; commands go in and events come out as short texts.

#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod camera;
#[cfg(target_os = "android")]
mod codec;
#[cfg_attr(all(not(target_os = "android"), not(test)), expect(dead_code, reason = "only tested here"))]
mod contacts;
#[cfg(target_os = "android")]
mod contactsjni;
#[cfg(target_os = "android")]
mod egl;
#[cfg_attr(all(not(target_os = "android"), not(test)), expect(dead_code, reason = "only tested here"))]
mod opus;
#[cfg_attr(all(not(target_os = "android"), not(test)), expect(dead_code, reason = "only tested here"))]
mod outside;
#[cfg(target_os = "android")]
mod receiving;
#[cfg(target_os = "android")]
mod sending;
#[cfg(target_os = "android")]
mod sound;
