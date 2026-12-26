// SPDX-License-Identifier: GPL-3.0-or-later
//! When the sound and the picture of the guest are played: a small buffer which grows with the
//! unevenness of the network and shrinks again, and a clock which keeps the picture with the
//! sound. No input or output here.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Samples of 48 kHz mono in one millisecond.
pub const MILLISECOND: usize = 48;
/// The least and most sound held back.
const LEAST: Duration = Duration::from_millis(20);
const MOST: Duration = Duration::from_millis(300);
/// Held on top of the lateness seen, so that one packet a little later still arrives in time.
const MARGIN: Duration = Duration::from_millis(10);
/// How long the earliest arrival stays the measure, and how long lateness is remembered.
const BASE: Duration = Duration::from_secs(10);
const SEEN: Duration = Duration::from_secs(3);
/// How fast the buffer gets smaller again.
const SHRINK_PER_SECOND: Duration = Duration::from_millis(10);

/// The delay wanted for the unevenness of the network.
pub struct Jitter {
    /// Arrival minus time of the sound, in microseconds, with the arrival.
    transit: VecDeque<(Instant, i64)>,
    target: Duration,
    started: Option<Instant>,
    updated: Option<Instant>,
}

impl Default for Jitter {
    fn default() -> Self {
        Jitter { transit: VecDeque::new(), target: LEAST + MARGIN, started: None, updated: None }
    }
}

impl Jitter {
    /// One packet of sound, `media` nanoseconds into the sender's stream, arrived now. Returns the
    /// delay wanted.
    pub fn arrived(&mut self, media: u64, now: Instant) -> Duration {
        let started = *self.started.get_or_insert(now);
        let transit = now.duration_since(started).as_micros() as i64 - (media / 1000) as i64;
        self.transit.push_back((now, transit));
        while self.transit.front().is_some_and(|(at, _)| now.duration_since(*at) > BASE) {
            self.transit.pop_front();
        }
        let base = self.transit.iter().map(|(_, t)| *t).min().unwrap_or(transit);
        let mut late: Vec<i64> = self
            .transit
            .iter()
            .filter(|(at, _)| now.duration_since(*at) <= SEEN)
            .map(|(_, t)| t - base)
            .collect();
        late.sort_unstable();
        // Nineteen of twenty packets arrive in time.
        let late = late.get((late.len() * 95 / 100).min(late.len().saturating_sub(1))).copied().unwrap_or(0);
        let wanted = (Duration::from_micros(late.max(0) as u64) + MARGIN).clamp(LEAST, MOST);
        let since = self.updated.map_or(Duration::ZERO, |t| now.duration_since(t));
        self.updated = Some(now);
        if wanted >= self.target {
            self.target = wanted;
        } else {
            let step = SHRINK_PER_SECOND.mul_f64(since.as_secs_f64());
            self.target = self.target.saturating_sub(step).max(wanted);
        }
        self.target
    }

    #[cfg(test)]
    fn target(&self) -> Duration {
        self.target
    }
}

/// Decoded sound waiting to be played, 48 kHz mono.
#[derive(Default)]
pub struct Ring {
    samples: VecDeque<i16>,
    /// Time of the sound after the newest sample, in nanoseconds of the sender.
    end: Option<u64>,
    /// Waiting until enough sound is there.
    primed: bool,
    /// Pieces dropped to get back to the wanted delay.
    pub dropped: u64,
    /// Times the sound ran out.
    pub underruns: u64,
    /// Pulls in a row with more than wanted.
    over: u32,
}

/// Pulls with too much sound before a piece is dropped: about a second of 10 ms pieces.
const PATIENCE: u32 = 100;
/// More than this beyond the wanted delay is cut at once; a speaker which missed its turns would
/// never be caught up with piece by piece.
const FAR: usize = 60 * MILLISECOND;

impl Ring {
    /// Samples held.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Adds sound which begins `media` nanoseconds into the sender's stream.
    pub fn push(&mut self, sound: &[i16], media: u64) {
        self.samples.extend(sound);
        self.end = Some(media + samples_to_nanoseconds(sound.len()));
    }

    /// Fills `out`, with silence while there is nothing to play, and returns the time of its
    /// first sample if it holds sound.
    pub fn pull(&mut self, out: &mut [i16], target: Duration) -> Option<u64> {
        let wanted = target.as_micros() as usize * MILLISECOND / 1000;
        if !self.primed {
            if self.samples.len() < wanted.max(out.len()) {
                out.fill(0);
                return None;
            }
            self.primed = true;
            // What gathered before the speaker took its first block would delay the whole call.
            let extra = self.samples.len().saturating_sub(wanted.max(out.len()) + out.len());
            self.samples.drain(..extra);
            self.dropped += u64::from(extra > 0);
        }
        if self.samples.len() < out.len() {
            // Ran out: play what is left and wait again.
            let left = self.samples.len();
            for (to, from) in out.iter_mut().zip(self.samples.drain(..)) {
                *to = from;
            }
            out[left..].fill(0);
            self.primed = false;
            self.over = 0;
            self.underruns += 1;
            return None;
        }
        // Far more than wanted for a while: the delay would stay for the rest of the call.
        let spare = wanted + 40 * MILLISECOND;
        self.over = if self.samples.len() > spare + out.len() { self.over + 1 } else { 0 };
        if self.over > PATIENCE || self.samples.len() > wanted + 5 * FAR {
            let excess = self.samples.len().saturating_sub(wanted + out.len());
            let drop = if excess > FAR { excess } else { out.len().min(self.samples.len() - out.len()) };
            self.samples.drain(..drop);
            self.dropped += 1;
            self.over = 0;
        }
        let time = self.end.map(|end| end.saturating_sub(samples_to_nanoseconds(self.samples.len())));
        let count = out.len();
        for (to, from) in out.iter_mut().zip(self.samples.drain(..count)) {
            *to = from;
        }
        time
    }
}

fn samples_to_nanoseconds(samples: usize) -> u64 {
    samples as u64 * 1_000_000 / MILLISECOND as u64
}

/// Keeps the picture with the sound. The times of both streams are those of the sender's clock;
/// what the sound shows is how long after its time the sender's sound is heard here.
#[derive(Default)]
pub struct LipSync {
    /// Heard at, minus sent time, in microseconds. Relative to `origin`.
    offset: Option<i64>,
    origin: Option<Instant>,
}

/// A picture never waits longer than this for its sound.
const LONGEST_WAIT: Duration = Duration::from_millis(500);

impl LipSync {
    /// The sound sent at `sent` microseconds of the sender's clock is heard `at`.
    pub fn heard(&mut self, sent: i64, at: Instant) {
        let origin = *self.origin.get_or_insert(at);
        let now = at.saturating_duration_since(origin).as_micros() as i64 - sent;
        // Smoothed: the sound card takes its blocks a little unevenly.
        self.offset = Some(match self.offset {
            Some(offset) if (now - offset).abs() < 200_000 => offset + (now - offset) / 16,
            _ => now,
        });
    }

    /// When the picture sent at `sent` is to be shown, having arrived `now`.
    pub fn due(&self, sent: i64, now: Instant) -> Instant {
        let (Some(offset), Some(origin)) = (self.offset, self.origin) else { return now };
        let at = sent + offset;
        let due = origin + Duration::from_micros(at.max(0) as u64);
        due.clamp(now, now + LONGEST_WAIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: u64 = 20_000_000;

    /// Packets of 20 ms, each arriving `late(n)` milliseconds after its time.
    fn run(jitter: &mut Jitter, start: Instant, from: u64, to: u64, late: impl Fn(u64) -> u64) -> Duration {
        for n in from..to {
            jitter.arrived(n * FRAME, start + Duration::from_millis(n * 20 + 30 + late(n)));
        }
        jitter.target()
    }

    #[test]
    fn an_even_network_gets_a_small_buffer() {
        let target = run(&mut Jitter::default(), Instant::now(), 0, 500, |_| 0);
        assert!(target <= Duration::from_millis(30), "{target:?}");
    }

    #[test]
    fn an_uneven_network_gets_a_larger_one_and_gives_it_back() {
        let (mut jitter, start) = (Jitter::default(), Instant::now());
        let target = run(&mut jitter, start, 0, 500, |n| if n % 7 == 0 { 80 } else { 0 });
        assert!(target >= Duration::from_millis(80) && target <= Duration::from_millis(120), "{target:?}");
        let calm = run(&mut jitter, start, 500, 1500, |_| 0);
        assert!(calm <= Duration::from_millis(30), "{calm:?}");
    }

    #[test]
    fn a_single_late_packet_does_not_grow_the_buffer_for_long() {
        let target = run(&mut Jitter::default(), Instant::now(), 0, 500, |n| if n == 250 { 200 } else { 0 });
        assert!(target <= Duration::from_millis(30), "{target:?}");
    }

    #[test]
    fn a_ring_waits_runs_out_and_drops_what_is_too_much() {
        let target = Duration::from_millis(30);
        let (mut ring, mut out) = (Ring::default(), [0i16; 480]);
        ring.push(&[1; 960], 0);
        assert_eq!(ring.pull(&mut out, target), None, "not yet");
        assert!(out.iter().all(|&s| s == 0));
        ring.push(&[1; 960], 20_000_000);
        assert_eq!(ring.pull(&mut out, target), Some(0));
        assert_eq!(ring.pull(&mut out, target), Some(10_000_000));
        ring.pull(&mut out, target);
        ring.pull(&mut out, target);
        assert_eq!(ring.pull(&mut out, target), None);
        assert_eq!(ring.underruns, 1);
        // A second of sound at once: what is too much goes.
        ring.push(&[1; 48_000], 40_000_000);
        ring.pull(&mut out, target);
        assert_eq!(ring.dropped, 1);
    }

    #[test]
    fn a_steady_surplus_is_dropped_after_a_while() {
        let target = Duration::from_millis(30);
        let (mut ring, mut out) = (Ring::default(), [0i16; 480]);
        ring.push(&[1; 9600], 0);
        for n in 0..300 {
            ring.pull(&mut out, target);
            ring.push(&[1; 480], 200_000_000 + n * 10_000_000);
        }
        assert!(ring.dropped >= 1);
        assert!(ring.len() <= 9600);
    }

    #[test]
    fn pictures_wait_for_their_sound_but_not_forever() {
        let (mut sync, start) = (LipSync::default(), Instant::now());
        assert_eq!(sync.due(1_000_000, start), start, "no sound yet: at once");
        // Sound sent at 0 is heard 100 ms after start: the picture of the same moment waits.
        sync.heard(0, start + Duration::from_millis(100));
        let due = sync.due(40_000, start + Duration::from_millis(60));
        assert_eq!(due, start + Duration::from_millis(140));
        assert_eq!(sync.due(10_000_000, start), start + LONGEST_WAIT);
        assert_eq!(sync.due(0, start + Duration::from_secs(2)), start + Duration::from_secs(2));
    }

    #[test]
    fn a_speaker_which_falls_behind_does_not_add_delay() {
        let mut ring = Ring::default();
        let target = Duration::from_millis(30);
        let mut out = [0; 480];
        // A minute in which the speaker takes four per cent less than arrives.
        for n in 0..6000 {
            ring.push(&[1; 480], n * 10_000_000);
            if n % 25 != 0 {
                ring.pull(&mut out, target);
            }
            assert!(ring.len() <= 140 * MILLISECOND, "{} ms after {n} pieces", ring.len() / MILLISECOND);
        }
        assert_eq!(ring.underruns, 0);
    }
}
