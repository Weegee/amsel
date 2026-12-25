// SPDX-License-Identifier: GPL-3.0-or-later
//! Lalia: one-to-one voice and video calls by link.

// The command that uses this module follows with the connection.
#[allow(dead_code)]
mod link;
#[allow(dead_code)]
mod measure;
#[allow(dead_code)]
mod media;

fn main() {
    println!("lalia {}", env!("CARGO_PKG_VERSION"));
}
