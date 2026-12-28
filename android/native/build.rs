// SPDX-License-Identifier: GPL-3.0-or-later
//! ndk-sys names the camera functions but not their library. Whatever else has no library fails the
//! build here and not the start of the app.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        println!("cargo:rustc-link-lib=camera2ndk");
        println!("cargo:rustc-link-arg-cdylib=-Wl,-z,defs");
    }
}
