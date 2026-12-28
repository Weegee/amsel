// SPDX-License-Identifier: GPL-3.0-or-later
//! The JNI layer of the Android app. So far it only lets the app ask whether the core works on
//! this device; commands and events of a call come with `media::Platform` for Android.

use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr};

use amsel_core::link::{Invite, Refusal, VERSION};
use anyhow::{Result, ensure};

/// Makes a link as for a call and throws it away: random numbers, key derivation and the check of
/// a first packet run on the processor of this device.
fn self_test_core() -> Result<()> {
    let invite = Invite::new([0; 32])?;
    let address = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    ensure!(!invite.fragment(4000, &[address]).is_empty(), "no link");
    ensure!(!invite.password().is_empty(), "no password");
    ensure!(invite.check(&[0]) == Err(Refusal::Noise), "noise is taken for a guest");
    Ok(())
}

/// `de.wg.amsel.Core.selfTest()`: the version of the link format, or -1 if the core does not work.
/// Neither of the two pointers of the Java virtual machine is used.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_selfTest(_env: *mut c_void, _this: *mut c_void) -> i32 {
    match self_test_core() {
        Ok(()) => i32::from(VERSION),
        Err(_) => -1,
    }
}
