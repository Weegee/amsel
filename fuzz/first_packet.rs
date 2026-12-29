// SPDX-License-Identifier: GPL-3.0-or-later
//! The first packet of a stranger: never a guest, never a panic.
#![no_main]

#[path = "../core/src/link.rs"]
#[allow(dead_code)]
mod link;
#[path = "../core/src/turn.rs"]
#[allow(dead_code)]
mod turn;

use std::sync::LazyLock;

static INVITE: LazyLock<link::Invite> = LazyLock::new(|| link::Invite::new([7; 32]).expect("random numbers"));

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    assert!(INVITE.check(data).is_err());
});
