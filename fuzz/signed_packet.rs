// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes after the signature: any numbers a guest with the link could tell, never a panic.
#![no_main]

#[path = "../core/src/link.rs"]
#[allow(dead_code)]
mod link;
#[path = "../core/src/turn.rs"]
#[allow(dead_code)]
mod turn;

use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD as ICE;

static INVITE: LazyLock<link::Invite> = LazyLock::new(|| link::Invite::new([7; 32]).expect("random numbers"));

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((numbers, rest)) = data.split_first_chunk::<48>() else { return };
    let number = |at: usize| u32::from_be_bytes([numbers[at], numbers[at + 1], numbers[at + 2], numbers[at + 3]]);
    // STUN names are text; longer ones than these cannot be sent at all.
    let text = |bytes: &[u8]| bytes.iter().map(|b| char::from(b'0' + b % 64)).collect::<String>();
    let (ufrag, password) = rest.split_at(rest.len() / 2);
    let guest = link::Guest {
        local_ufrag: String::new(),
        ufrag: text(&ufrag[..ufrag.len().min(8)]),
        password: if password.len() < 18 { "00112233445566778899aabbccddeeff".into() } else { ICE.encode(&password[..18]) },
        fingerprint: numbers[..32].to_vec(),
        opus: numbers[32],
        h264: numbers[33],
        rtx: Some(numbers[34]),
        mid_ext: numbers[35] >> 4,
        twcc_ext: numbers[35] & 15,
        audio_ssrc: number(36),
        video_ssrc: number(40),
        rtx_ssrc: Some(number(44)),
        local: rest.first_chunk().map(|a: &[u8; 4]| std::net::SocketAddrV4::new((*a).into(), number(44) as u16)),
    };
    let name = format!("{}:{}", INVITE.pack(&guest), guest.ufrag);
    if name.len() <= 128 {
        let _ = INVITE.check(&link::request(&name, INVITE.password()));
    }
});
