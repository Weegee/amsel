// SPDX-License-Identifier: GPL-3.0-or-later
//! How much picture the network gets: bitrate, size and full pictures. The encoder of each platform
//! only does what is decided here.

use std::time::{Duration, Instant};

/// Largest video bitrate in kbit/s for a picture height.
pub fn max_kbit(height: i32) -> u32 {
    if height >= 720 { 1500 } else { 800 }
}

/// Video bitrate in kbit/s before the bandwidth estimate says otherwise.
const KBIT: u32 = 600;
/// The smallest bitrate the encoder is ever told.
pub const KBIT_MIN: u32 = 150;

/// Video bitrate in kbit/s and picture height from the narrowest network upwards. A narrow one
/// gets less sharpness first; the pictures per second stay.
const STEPS: [(u32, i32); 8] =
    [(150, 270), (240, 360), (330, 360), (450, 360), (600, 540), (800, 540), (1100, 720), (1500, 720)];

/// Speech bitrate in kbit/s: transparent with room to spare.
pub const SPEECH_KBIT: u32 = 64;
/// The speech bitrate on a narrow network: still good speech.
pub const SPEECH_KBIT_NARROW: u32 = 24;

/// What the encoder of the speech is told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Speech {
    pub kbit: u32,
    /// The loss in percent which the packets are to survive. Above 0 each one also carries the
    /// one before it in a coarse form, and Opus leaves its best way to code for that.
    pub loss: u32,
}

/// Fits the speech to the network.
pub struct SpeechRate {
    now: Speech,
    lost: Option<Instant>,
}

impl Default for SpeechRate {
    fn default() -> Self {
        SpeechRate { now: Speech { kbit: SPEECH_KBIT, loss: 0 }, lost: None }
    }
}

impl SpeechRate {
    /// How long the protection stays after the last loss.
    const CALM: Duration = Duration::from_secs(10);

    /// `estimate` is the bandwidth in kbit/s, `loss` the share of the packets lost, 0 to 1.
    /// Returns the new values if they changed.
    pub fn fit(&mut self, estimate: Option<u32>, loss: Option<f32>, at: Instant) -> Option<Speech> {
        let mut next = self.now;
        match estimate {
            Some(..250) => next.kbit = SPEECH_KBIT_NARROW,
            Some(400..) => next.kbit = SPEECH_KBIT,
            // Near one of the limits it does not switch to and fro.
            _ => {}
        }
        let percent = (loss.unwrap_or(0.0) * 100.0).ceil() as u32;
        if percent > 0 {
            self.lost = Some(at);
            // In steps of five, for the encoder does not need to follow every report.
            next.loss = next.loss.max(percent.next_multiple_of(5).min(20));
        } else if self.lost.is_some_and(|lost| at - lost >= Self::CALM) {
            (self.lost, next.loss) = (None, 0);
        }
        (next != self.now).then(|| {
            self.now = next;
            next
        })
    }
}

/// The step the encoder runs at, chosen from the bandwidth estimate and from what the encoder
/// really produces: the one of AMD runs about a tenth above the bitrate it is told.
pub struct Rate {
    /// Number of steps allowed for the chosen picture height.
    steps: usize,
    step: usize,
    estimate: Option<u32>,
    changed: Option<Instant>,
    /// Since when the estimate has room for the next step.
    room: Option<Instant>,
    /// Until the first step down, the estimate is still finding the width of the network.
    dropped: bool,
    /// What the encoder is told, as a share of the step.
    factor: f64,
    /// Bytes encoded at the start of the stretch now measured.
    measure: Option<(Instant, u64)>,
}

impl Rate {
    /// Time after a change before the next one down and before the output is measured.
    pub const DOWN: Duration = Duration::from_secs(1);
    const SETTLE: Duration = Duration::from_secs(3);
    const MEASURE: Duration = Duration::from_secs(4);
    /// Time the estimate has to have room before a step up.
    const UP: Duration = Duration::from_secs(5);

    pub fn new(height: i32) -> Self {
        let steps = STEPS.iter().filter(|(k, h)| *h <= height && *k <= max_kbit(height)).count();
        let step = STEPS.iter().position(|&(k, _)| k == KBIT).unwrap_or(0).min(steps - 1);
        let (estimate, changed, room, dropped, factor, measure) = (None, None, None, false, 1.0, None);
        Rate { steps, step, estimate, changed, room, dropped, factor, measure }
    }

    /// The bitrate the encoder is to be told now.
    pub fn kbit(&self) -> u32 {
        ((f64::from(STEPS[self.step].0) * self.factor) as u32).max(KBIT_MIN)
    }

    /// Height of the pictures now sent.
    pub fn height(&self) -> i32 {
        STEPS[self.step].1
    }

    /// Whether the network allows less than the chosen picture size at its full bitrate.
    pub fn narrowed(&self) -> bool {
        let full = STEPS[self.steps - 1].0;
        self.step + 1 < self.steps && self.estimate.is_some_and(|e| e < full)
    }

    /// The largest allowed step the estimate has room for.
    fn fitting(&self, estimate: u32) -> usize {
        STEPS[..self.steps].iter().rposition(|&(k, _)| k <= estimate).unwrap_or(0)
    }

    /// Takes the newest estimate, the bytes encoded so far and whether pictures are being held
    /// back from the encoder. Returns the bitrate and height to set when either changes.
    pub fn next(
        &mut self,
        estimate: Option<u32>,
        bytes: u64,
        held: bool,
        now: Instant,
    ) -> Option<(u32, i32)> {
        self.estimate = estimate.or(self.estimate);
        let before = (self.kbit(), STEPS[self.step].1);
        let step_kbit = STEPS[self.step].0;
        let since = |d: Duration| self.changed.is_none_or(|t| now >= t + d);
        let settled = since(Self::SETTLE);
        if let Some(estimate) = self.estimate {
            let down = estimate < step_kbit && self.step > 0;
            if down && (since(Self::DOWN) || estimate * 10 < step_kbit * 6) {
                self.step = self.fitting(estimate);
                self.dropped = true;
                self.changed = Some(now);
                self.room = None;
            } else if self.step + 1 < self.steps && estimate * 100 >= STEPS[self.step + 1].0 * 105 {
                let waited = now >= *self.room.get_or_insert(now) + Self::UP;
                if waited || (!self.dropped && since(Self::DOWN)) {
                    self.step += 1;
                    self.changed = Some(now);
                    self.room = None;
                }
            } else {
                self.room = None;
            }
        }
        // With pictures held back the encoder delivers less than it would: nothing to learn from.
        if self.changed == Some(now) || held {
            self.measure = None;
        } else if settled {
            let (from, then) = *self.measure.get_or_insert((now, bytes));
            // The first look is a short one: until then the encoder overshoots unchecked.
            let stretch = if self.factor < 1.0 { Self::MEASURE } else { Self::MEASURE / 2 };
            if now >= from + stretch {
                let real = (bytes - then) as f64 * 8.0 / 1000.0 / (now - from).as_secs_f64();
                let wanted = f64::from(STEPS[self.step].0);
                // Headers and sound come on top, so the pictures aim a little below the step. Far
                // below, something is given back; not sooner, as each change costs a full picture.
                // At the smallest bitrate a lower factor changes nothing and would only be paid
                // for on the way up.
                let over = real > wanted * 1.02 && self.kbit() > KBIT_MIN;
                if over || (self.factor < 1.0 && real < wanted * 0.9) {
                    self.factor = (self.factor * wanted * 0.96 / real).clamp(0.6, 1.0);
                    self.changed = Some(now);
                }
                self.measure = None;
            }
        }
        let after = (self.kbit(), STEPS[self.step].1);
        (after != before).then_some(after)
    }
}

/// Requests for a full picture: the first is answered at once, further ones within GAP are kept
/// and answered together. A full picture is several times the size of another one, so a guest
/// must not get one for each request.
#[derive(Default)]
pub struct Keyframes {
    forced: Option<Instant>,
    pending: bool,
}

impl Keyframes {
    const GAP: Duration = Duration::from_millis(300);

    /// Takes a request. True if a full picture is to be made now.
    pub fn ask(&mut self, now: Instant) -> bool {
        self.pending = true;
        self.due(now)
    }

    /// True if a kept request has waited long enough.
    pub fn due(&mut self, now: Instant) -> bool {
        let due = self.pending && self.forced.is_none_or(|t| now >= t + Self::GAP);
        if due {
            self.forced = Some(now);
            self.pending = false;
        }
        due
    }

    /// The encoder made a full picture by itself, which answers a kept request.
    pub fn delivered(&mut self) {
        self.pending = false;
    }

    /// Time until the kept request is due.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let forced = self.forced.filter(|_| self.pending)?;
        Some((forced + Self::GAP).saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_gives_way_on_a_narrow_network_only() {
        let (mut rate, t) = (SpeechRate::default(), Instant::now());
        let mut kbit = |estimate| rate.fit(Some(estimate), None, t).map(|s| s.kbit);
        assert_eq!(kbit(2000), None);
        assert_eq!(kbit(300), None);
        assert_eq!(kbit(200), Some(24));
        assert_eq!(kbit(300), None);
        assert_eq!(kbit(400), Some(64));
    }

    #[test]
    fn speech_is_protected_from_the_first_loss_until_the_network_is_calm() {
        let (mut rate, t) = (SpeechRate::default(), Instant::now());
        let after = |seconds| t + Duration::from_secs(seconds);
        let loss = |speech: Option<Speech>| speech.map(|s| s.loss);
        assert_eq!(rate.fit(None, Some(0.0), t), None);
        assert_eq!(loss(rate.fit(None, Some(0.004), t)), Some(5));
        assert_eq!(loss(rate.fit(None, Some(0.12), after(1))), Some(15));
        assert_eq!(rate.fit(None, Some(0.02), after(2)), None);
        assert_eq!(rate.fit(None, Some(0.0), after(11)), None);
        assert_eq!(loss(rate.fit(None, Some(0.0), after(12))), Some(0));
        assert_eq!(loss(rate.fit(None, Some(0.9), after(13))), Some(20));
    }

    #[test]
    fn a_rate_follows_a_drop_at_once() {
        let (mut rate, t) = (Rate::new(720), Instant::now());
        assert_eq!(rate.next(Some(1500), 0, false, t), Some((800, 540)));
        assert_eq!(rate.next(None, 0, false, t + Rate::DOWN), Some((1100, 720)));
        assert_eq!(rate.next(Some(1600), 0, false, t + Rate::DOWN * 2), Some((1500, 720)));
        assert_eq!(rate.next(Some(300), 0, false, t + Rate::DOWN * 2), Some((240, 360)));
        assert_eq!(rate.next(Some(10), 0, false, t + Rate::DOWN * 2), Some((150, 270)));
    }

    #[test]
    fn a_rate_at_a_border_changes_at_most_once_in_five_seconds() {
        let (mut rate, t) = (Rate::new(720), Instant::now());
        rate.next(Some(700), 0, false, t);
        rate.next(Some(500), 0, false, t + Rate::DOWN);
        let mut changes = 0;
        for n in 0..100u64 {
            let estimate = if n % 2 == 0 { 700 } else { 620 };
            let at = t + Rate::DOWN + Duration::from_millis(n * 100);
            changes += usize::from(rate.next(Some(estimate), 0, false, at).is_some());
        }
        assert!(changes <= 2, "{changes} changes in ten seconds");
    }

    #[test]
    fn a_rate_corrects_an_encoder_which_overshoots() {
        let (mut rate, t) = (Rate::new(540), Instant::now());
        rate.next(Some(900), 0, false, t);
        assert_eq!(rate.kbit(), 800);
        // Five times what was asked for, again and again.
        let mut bytes = 0;
        for n in 1..300u64 {
            bytes += 500_000 / 10;
            rate.next(None, bytes, false, t + Duration::from_millis(n * 100));
        }
        assert_eq!(rate.factor, 0.6);
        assert_eq!(rate.kbit(), 480);
    }

    #[test]
    fn a_rate_keeps_its_factor_at_the_smallest_step() {
        let (mut rate, t) = (Rate::new(540), Instant::now());
        rate.next(Some(10), 0, false, t);
        // 182 kbit/s, as the encoder of AMD delivers when told 150.
        let mut bytes = 0;
        for n in 1..600u64 {
            bytes += 2275;
            rate.next(None, bytes, false, t + Duration::from_millis(n * 100));
        }
        assert_eq!((rate.step, rate.factor), (0, 1.0));
    }

    #[test]
    fn a_rate_ignores_a_stretch_with_pictures_held_back() {
        let (mut rate, t) = (Rate::new(540), Instant::now());
        rate.next(Some(900), 0, false, t);
        // Far too much, but pictures are held back in every stretch.
        let mut bytes = 0;
        for n in 1..300u64 {
            bytes += 500_000 / 10;
            rate.next(None, bytes, n % 15 == 0, t + Duration::from_millis(n * 100));
        }
        assert_eq!(rate.factor, 1.0);
    }

    #[test]
    fn a_rate_never_exceeds_the_chosen_height() {
        for (height, most) in [(540, (800, 540)), (720, (1500, 720))] {
            let (mut rate, t) = (Rate::new(height), Instant::now());
            for n in 0..20u64 {
                rate.next(Some(100_000), 0, false, t + Duration::from_secs(n * 6));
            }
            assert_eq!((rate.kbit(), STEPS[rate.step].1), most);
        }
    }

    #[test]
    fn keyframes_are_answered_at_once_but_not_in_a_row() {
        let (mut keyframes, t) = (Keyframes::default(), Instant::now());
        let ms = |n| t + Duration::from_millis(n);
        assert!(keyframes.ask(ms(0)));
        assert!(!keyframes.ask(ms(10)));
        assert!(!keyframes.ask(ms(20)));
        assert_eq!(keyframes.wait(ms(20)), Some(Duration::from_millis(280)));
        assert!(!keyframes.due(ms(299)));
        assert!(keyframes.due(ms(300)));
        assert!(!keyframes.due(ms(700)));
        assert!(keyframes.ask(ms(700)));
        assert!(!keyframes.ask(ms(750)));
        keyframes.delivered();
        assert!(!keyframes.due(ms(2000)));
    }
}
