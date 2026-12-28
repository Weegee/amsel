// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound codec: libopus with its own repair of lost packets, 48 kHz mono.

use std::ptr::NonNull;

use amsel_core::rate::{SPEECH_KBIT, Speech};
use anyhow::{Result, ensure};
use opusic_sys as sys;

/// Samples of one packet: 20 ms.
pub const PACKET: usize = 960;
/// The longest packet Opus knows, 120 ms.
const LONGEST: usize = 5760;
/// A longer gap is better left silent.
const BRIDGED: u64 = 200_000_000;

fn nanoseconds(samples: usize) -> u64 {
    samples as u64 * 1_000_000_000 / 48_000
}

pub struct Encoder(NonNull<sys::OpusEncoder>);

// SAFETY: the state belongs to this value alone and is not tied to a thread.
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new() -> Result<Self> {
        let mut error = 0;
        // SAFETY: a valid rate and channel count; the state is checked below.
        let state = unsafe { sys::opus_encoder_create(48_000, 1, sys::OPUS_APPLICATION_VOIP, &mut error) };
        let state = NonNull::new(state).filter(|_| error == sys::OPUS_OK);
        let mut encoder = Encoder(state.ok_or_else(|| anyhow::anyhow!("opus encoder: {error}"))?);
        for (request, value) in
            [(sys::OPUS_SET_SIGNAL_REQUEST, sys::OPUS_SIGNAL_VOICE), (sys::OPUS_SET_INBAND_FEC_REQUEST, 1)]
        {
            encoder.set(request, value)?;
        }
        encoder.fit(Speech { kbit: SPEECH_KBIT, loss: 0 })?;
        Ok(encoder)
    }

    /// Fits bitrate and protection against loss to the network.
    pub fn fit(&mut self, speech: Speech) -> Result<()> {
        self.set(sys::OPUS_SET_BITRATE_REQUEST, speech.kbit as i32 * 1000)?;
        self.set(sys::OPUS_SET_PACKET_LOSS_PERC_REQUEST, speech.loss as i32)
    }

    fn set(&mut self, request: i32, value: i32) -> Result<()> {
        // SAFETY: each request used here takes one int.
        let status = unsafe { sys::opus_encoder_ctl(self.0.as_ptr(), request, value) };
        ensure!(status == sys::OPUS_OK, "opus setting {request}: {status}");
        Ok(())
    }

    pub fn encode(&mut self, sound: &[i16; PACKET]) -> Result<Vec<u8>> {
        let mut packet = vec![0; 1275];
        // SAFETY: both lengths are those of the buffers.
        let size = unsafe {
            sys::opus_encode(
                self.0.as_ptr(),
                sound.as_ptr(),
                PACKET as i32,
                packet.as_mut_ptr(),
                packet.len() as i32,
            )
        };
        ensure!(size > 0, "opus encoder: {size}");
        packet.truncate(size as usize);
        Ok(packet)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: made by opus_encoder_create and not used any more.
        unsafe { sys::opus_encoder_destroy(self.0.as_ptr()) }
    }
}

pub struct Decoder {
    state: NonNull<sys::OpusDecoder>,
    /// Time the next packet should carry; 0 before the first.
    next: u64,
}

// SAFETY: as for the encoder.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Result<Self> {
        let mut error = 0;
        // SAFETY: a valid rate and channel count; the state is checked below.
        let state = unsafe { sys::opus_decoder_create(48_000, 1, &mut error) };
        let state = NonNull::new(state).filter(|_| error == sys::OPUS_OK);
        Ok(Decoder { state: state.ok_or_else(|| anyhow::anyhow!("opus decoder: {error}"))?, next: 0 })
    }

    /// Hands out the sound of a packet with its time, and before it what bridges a gap: the copy
    /// this packet has of the one before, and guesses for what is still missing. Without a lost
    /// packet a jump is a pause of the speaker. What is no Opus packet is left out.
    pub fn decode(&mut self, packet: &[u8], pts: u64, contiguous: bool, mut out: impl FnMut(&[i16], u64)) {
        let gap = pts.saturating_sub(self.next);
        if !contiguous && self.next > 0 && gap > 0 && gap <= BRIDGED {
            let mut missing = (gap * 48 / 1_000_000) as usize;
            // Opus bridges in steps of 2.5 ms.
            missing -= missing % 120;
            let copied = missing.min(PACKET);
            let mut at = pts - nanoseconds(missing);
            while missing > copied {
                let guessed = (missing - copied).min(PACKET);
                self.run(&[], guessed, false, |sound| out(sound, at));
                at += nanoseconds(guessed);
                missing -= guessed;
            }
            if copied > 0 {
                self.run(packet, copied, true, |sound| out(sound, at));
            }
        }
        let mut length = 0;
        self.run(packet, LONGEST, false, |sound| {
            length = sound.len();
            out(sound, pts);
        });
        if length > 0 {
            self.next = pts + nanoseconds(length);
        }
    }

    fn run(&mut self, packet: &[u8], samples: usize, copy: bool, out: impl FnOnce(&[i16])) {
        let mut sound = [0i16; LONGEST];
        let data = if packet.is_empty() { std::ptr::null() } else { packet.as_ptr() };
        // SAFETY: `samples` is at most the length of `sound`; no data means a lost packet.
        let got = unsafe {
            sys::opus_decode(
                self.state.as_ptr(),
                data,
                packet.len() as i32,
                sound.as_mut_ptr(),
                samples as i32,
                i32::from(copy),
            )
        };
        if got > 0 {
            out(&sound[..got as usize]);
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: made by opus_decoder_create and not used any more.
        unsafe { sys::opus_decoder_destroy(self.state.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: u64 = 20_000_000;

    /// A tone, soft before the packet `loud`, on a network which loses packets.
    fn packets(count: usize, loud: usize) -> Vec<Vec<u8>> {
        let mut encoder = Encoder::new().unwrap();
        encoder.fit(Speech { kbit: SPEECH_KBIT, loss: 5 }).unwrap();
        let tone = |i: usize| {
            let height = if i < loud * PACKET { 300.0 } else { 8000.0 };
            (height * (i as f64 * 440.0 * std::f64::consts::TAU / 48_000.0).sin()) as i16
        };
        (0..count).map(|n| encoder.encode(&std::array::from_fn(|i| tone(n * PACKET + i))).unwrap()).collect()
    }

    fn loudness(sound: &[i16]) -> f64 {
        (sound.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / sound.len() as f64).sqrt()
    }

    /// Decodes all but the lost ones; the first packet is at one second.
    fn decoded(packets: &[Vec<u8>], lost: &[usize]) -> Vec<(u64, Vec<i16>)> {
        let mut decoder = Decoder::new().unwrap();
        let (mut out, mut whole) = (Vec::new(), true);
        for (n, packet) in packets.iter().enumerate() {
            if lost.contains(&n) {
                whole = false;
                continue;
            }
            let pts = 1_000_000_000 + n as u64 * STEP;
            decoder.decode(packet, pts, whole, |sound, at| out.push((at, sound.to_vec())));
            whole = true;
        }
        out
    }

    #[test]
    fn sound_survives() {
        let out = decoded(&packets(50, 0), &[]);
        assert_eq!(out.len(), 50);
        assert!(
            out.iter()
                .enumerate()
                .all(|(n, (at, s))| *at == 1_000_000_000 + n as u64 * STEP && s.len() == PACKET)
        );
        assert!((loudness(&out[30].1) - 5657.0).abs() < 1200.0, "{}", loudness(&out[30].1));
    }

    #[test]
    fn lost_packets_are_bridged_in_time() {
        for lost in [&[22][..], &[20, 21, 22]] {
            let out = decoded(&packets(50, 22), lost);
            assert_eq!(out.iter().map(|(_, s)| s.len()).sum::<usize>(), 50 * PACKET);
            for pair in out.windows(2) {
                assert_eq!(pair[1].0, pair[0].0 + nanoseconds(pair[0].1.len()), "no gap and no overlap");
            }
            // The last lost one comes back from the copy in the packet after it: it is the first
            // loud one, and a guess from what came before would be soft.
            let (_, repaired) =
                out.iter().find(|(at, _)| *at == 1_000_000_000 + lost[lost.len() - 1] as u64 * STEP).unwrap();
            assert!(loudness(repaired) > 1000.0, "{}", loudness(repaired));
        }
    }

    #[test]
    fn a_pause_and_junk_add_nothing() {
        let packets = packets(2, 0);
        let mut decoder = Decoder::new().unwrap();
        let mut count = 0;
        decoder.decode(&packets[0], STEP, true, |_, _| count += 1);
        // Half a second later without a loss, and after a loss: silence either way.
        decoder.decode(&packets[1], 30 * STEP, true, |_, _| count += 1);
        decoder.decode(&packets[1], 60 * STEP, false, |_, _| count += 1);
        assert_eq!(count, 3);
        decoder.decode(&[0xff; 7], 61 * STEP, true, |_, _| count += 1);
        assert_eq!(count, 3);
    }
}
