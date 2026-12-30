// SPDX-License-Identifier: GPL-3.0-or-later
//! The speech chain: the microphone passes through here in blocks of 10 ms at 48 kHz mono before
//! it is encoded. First the high-pass filter and the echo canceller (WebRTC AEC3, with what the
//! speaker plays as its reference), then the noise removal, then loudness with a limiter.
//!
//! Noise is removed by DeepFilterNet 3. A device which cannot keep up steps down to RNNoise and
//! then to none, and stays there for the rest of the call.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use nnnoiseless::DenoiseState;
use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter};
use sonora::{AudioProcessing, Config, StreamConfig};

/// Samples in one block: 10 ms at 48 kHz.
pub const BLOCK: usize = 480;
/// Blocks of the played sound kept until the echo canceller takes them: 300 ms.
const HELD: usize = 30;
/// What the whole chain may take of one block: a tenth of one processor.
const BUDGET: Duration = Duration::from_millis(1);
/// Blocks over which the cost is judged: 2 s.
const WINDOW: u32 = 200;
/// Blocks a stage runs unheard before it takes over: longer than the delay of any stage, whose
/// first blocks are empty.
const WARM_UP: u32 = 6;

/// Cuts any length of sound into blocks.
#[derive(Default)]
pub struct Blocks(Vec<i16>);

impl Blocks {
    /// Calls `each` for every full block; what is left stays for the next time.
    pub fn push(&mut self, sound: &[i16], mut each: impl FnMut(&mut [i16; BLOCK])) {
        self.0.extend_from_slice(sound);
        let mut start = 0;
        while let Some(block) = self.0.get(start..start + BLOCK) {
            let mut block: [i16; BLOCK] = block.try_into().unwrap_or([0; BLOCK]);
            each(&mut block);
            start += BLOCK;
        }
        self.0.drain(..start);
    }
}

/// What the speaker played and the echo canceller has not seen yet.
#[derive(Default)]
pub struct Echo {
    played: VecDeque<[i16; BLOCK]>,
    blocks: Blocks,
}

impl Echo {
    pub fn played(&mut self, sound: &[i16]) {
        let played = &mut self.played;
        self.blocks.push(sound, |block| {
            if played.len() == HELD {
                played.pop_front();
            }
            played.push_back(*block);
        });
    }

    /// The oldest block not yet taken.
    pub fn take(&mut self) -> Option<[i16; BLOCK]> {
        self.played.pop_front()
    }
}

/// How noise is removed, from the best to not at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Noise {
    DeepFilter,
    RnNoise,
    Off,
}

/// Judges what the chain costs. One slow block says nothing; it takes two windows in a row in
/// which most blocks were over the budget.
#[derive(Default)]
struct Cost {
    blocks: u32,
    over: u32,
    bad_windows: u32,
}

impl Cost {
    /// True when the chain has to become cheaper.
    fn too_much(&mut self, took: Duration) -> bool {
        self.blocks += 1;
        self.over += u32::from(took > BUDGET);
        if self.blocks < WINDOW {
            return false;
        }
        self.bad_windows = if self.over > WINDOW / 2 { self.bad_windows + 1 } else { 0 };
        (self.blocks, self.over) = (0, 0);
        if self.bad_windows < 2 {
            return false;
        }
        self.bad_windows = 0;
        true
    }
}

fn processing(config: Config) -> AudioProcessing {
    let mono = StreamConfig::new(48_000, 1);
    AudioProcessing::builder().config(config).capture_config(mono).render_config(mono).build()
}

/// What is wrong with the own sound, judged over every five seconds.
#[derive(Default)]
pub struct Faults {
    /// Levels of what was played and has no block of the microphone yet. Sound comes in pieces of
    /// any length, so several played blocks may arrive before the first of the microphone.
    due: VecDeque<f32>,
    /// The fewest which were left waiting since the last judgement.
    spare: Option<usize>,
    /// The level paired last, held while nothing new was played.
    last: Option<f32>,
    /// Levels of the last blocks in dB: what the speaker played and what is about to be sent.
    far: Vec<f32>,
    near: Vec<f32>,
    /// Blocks which hit the limit of the microphone.
    clipped: usize,
    /// The other side hears itself.
    pub echo: bool,
    /// The microphone gets more than it can take.
    pub overdriven: bool,
}

/// Blocks of one judgement: 5 s.
const JUDGED: usize = 500;
/// Samples at the limit which make a block count, and how many such blocks are too many.
const AT_LIMIT: (usize, usize) = (5, 10);
/// Quieter than this is silence, in dB below full scale.
const QUIET: f32 = -50.0;
/// How long an echo may come after its sound, in blocks: as long as the canceller is fed.
const LAGS: usize = HELD;
/// How closely what is sent has to follow what was played to be its echo.
const FOLLOWS: f32 = 0.6;

/// The level of a block in dB below full scale, silence at -90.
fn level(block: &[i16]) -> f32 {
    let power = block.iter().map(|&s| (f32::from(s) / 32768.0).powi(2)).sum::<f32>() / block.len() as f32;
    (10.0 * power.max(1e-9).log10()).max(-90.0)
}

/// How alike two courses are, from -1 to 1.
fn alike(a: &[f32], b: &[f32]) -> f32 {
    let mean = |of: &[f32]| of.iter().sum::<f32>() / of.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let (mut both, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        both += (x - ma) * (y - mb);
        aa += (x - ma) * (x - ma);
        bb += (y - mb) * (y - mb);
    }
    if aa > 0.0 && bb > 0.0 { both / (aa * bb).sqrt() } else { 0.0 }
}

impl Faults {
    /// One block the speaker played.
    fn played(&mut self, block: &[i16; BLOCK]) {
        if self.due.len() == HELD {
            self.due.pop_front();
        }
        self.due.push_back(level(block));
    }

    /// One block of the microphone as it came and what is sent of it: it gets the oldest level
    /// which waits.
    fn block(&mut self, raw: &[i16; BLOCK], sent: &[i16; BLOCK]) {
        self.last = self.due.pop_front().or(self.last);
        let played = self.last.unwrap_or(-90.0);
        self.spare = Some(self.spare.map_or(self.due.len(), |least| least.min(self.due.len())));
        let limit = raw.iter().filter(|s| s.unsigned_abs() >= 32700).count();
        self.clipped += usize::from(limit >= AT_LIMIT.0);
        self.far.push(played);
        self.near.push(level(sent));
        if self.far.len() < JUDGED {
            return;
        }
        self.overdriven = self.clipped >= AT_LIMIT.1;
        // Without a second of sound from the other side nothing can be said, and what was stays.
        if self.far.iter().filter(|&&l| l > QUIET).count() >= JUDGED / 5 {
            self.echo = (0..LAGS).any(|lag| {
                let (far, near) = (&self.far[..JUDGED - lag], &self.near[lag..]);
                let both = far.iter().zip(near).filter(|&(&f, &n)| f > QUIET && n > QUIET).count();
                both >= JUDGED / 10 && alike(far, near) >= FOLLOWS
            });
        }
        self.far.clear();
        self.near.clear();
        self.clipped = 0;
        // What waited all the time is late for good, as after a speaker which started first.
        let late = self.spare.take().unwrap_or(0).min(self.due.len());
        self.due.drain(..late);
    }
}

/// The chain of one call.
pub struct Speech {
    faults: Faults,
    echo: AudioProcessing,
    deep: Box<dfn3_rs::Denoiser>,
    light: Box<DenoiseState<'static>>,
    loudness: AudioProcessing,
    /// Whether the person wants noise removed.
    wanted: Arc<AtomicBool>,
    /// The best stage this device can afford.
    best: Noise,
    /// The stage used for the last block.
    active: Noise,
    /// The stage about to take over, and how many blocks it still runs unheard.
    coming: Option<(Noise, u32)>,
    /// The next block starts softly, after a change of the stage.
    fade_in: bool,
    cost: Cost,
    held: bool,
    /// Time already spent on what the speaker played since the last block of the microphone.
    spent: Duration,
}

impl Speech {
    /// Allocates everything, so that nothing has to be made while sound runs. `wanted` may change
    /// at any time.
    pub fn new(wanted: Arc<AtomicBool>) -> Self {
        let echo = processing(Config {
            high_pass_filter: Some(HighPassFilter::default()),
            echo_canceller: Some(EchoCanceller::default()),
            ..Config::default()
        });
        let loudness = processing(Config {
            gain_controller2: Some(GainController2 {
                adaptive_digital: Some(AdaptiveDigital::default()),
                ..GainController2::default()
            }),
            ..Config::default()
        });
        let mut deep = Box::new(dfn3_rs::Denoiser::new());
        // Those of the original program. The library's own skip parts of the network in very clean
        // and very noisy blocks, which harms the voice, see docs/development/speech.md.
        deep.set_thresholds(-15.0, 35.0, 35.0);
        let active = if wanted.load(Relaxed) { Noise::DeepFilter } else { Noise::Off };
        Speech {
            faults: Faults::default(),
            echo,
            deep,
            light: DenoiseState::new(),
            loudness,
            wanted,
            best: Noise::DeepFilter,
            active,
            coming: None,
            fade_in: false,
            cost: Cost::default(),
            // For the window test: a machine which steps down would let its test tone through.
            held: std::env::var_os("AMSEL_NOISE_TEST").is_some(),
            spent: Duration::ZERO,
        }
    }

    /// Holds one stage whatever it costs, to measure and to compare.
    pub fn hold(&mut self, stage: Noise) {
        (self.best, self.active, self.held) = (stage, stage, true);
    }

    /// The stage the last block went through.
    pub fn stage(&self) -> Noise {
        self.active
    }

    /// What is wrong with the own sound.
    pub fn faults(&self) -> &Faults {
        &self.faults
    }

    /// Sound the speaker plays, in the order it plays it.
    pub fn heard(&mut self, block: &[i16; BLOCK]) {
        let start = Instant::now();
        self.faults.played(block);
        let mut unchanged = [0; BLOCK];
        // Fails only for a block of the wrong size, which the type rules out.
        let _ = self.echo.process_render_i16(block, &mut unchanged);
        self.spent += start.elapsed();
    }

    /// Cleans one block of the microphone.
    pub fn process(&mut self, block: &mut [i16; BLOCK]) {
        let start = Instant::now();
        let raw = *block;
        let mut out = [0; BLOCK];
        if self.echo.process_capture_i16(block, &mut out).is_ok() {
            *block = out;
        }
        self.remove_noise(block);
        self.faults.block(&raw, block);
        if self.loudness.process_capture_i16(block, &mut out).is_ok() {
            *block = out;
        }
        let took = std::mem::take(&mut self.spent) + start.elapsed();
        // While two stages run side by side the time says nothing about either.
        if !self.held && self.coming.is_none() && self.cost.too_much(took) {
            self.step_down();
        }
    }

    fn step_down(&mut self) {
        self.best = match self.best {
            Noise::DeepFilter => Noise::RnNoise,
            Noise::RnNoise | Noise::Off => Noise::Off,
        };
    }

    /// The stages differ in their delay, so a change goes through silence: the new one first runs
    /// unheard until sound comes out of it, then the last block of the old one fades out and the
    /// first of the new one fades in, without a click.
    fn remove_noise(&mut self, block: &mut [i16; BLOCK]) {
        let next = if self.wanted.load(Relaxed) { self.best } else { Noise::Off };
        if next == self.active {
            self.coming = None;
        } else if self.coming.is_none_or(|(stage, _)| stage != next) {
            if next == Noise::DeepFilter {
                self.deep.reset();
            }
            self.coming = Some((next, WARM_UP));
        }
        let input = *block;
        self.run(self.active, block);
        if std::mem::take(&mut self.fade_in) {
            fade(block, |i| i);
        }
        let Some((stage, left)) = self.coming else { return };
        self.run(stage, &mut { input });
        self.coming = Some((stage, left - 1));
        if left == 1 {
            fade(block, |i| BLOCK - 1 - i);
            (self.active, self.coming, self.fade_in) = (stage, None, true);
        }
    }

    fn run(&mut self, stage: Noise, block: &mut [i16; BLOCK]) {
        let mut output = [0.0; BLOCK];
        match stage {
            Noise::DeepFilter => {
                let input = block.map(|s| f32::from(s) / 32768.0);
                self.deep.process(&input, &mut output);
                *block = output.map(|s| (s * 32768.0).round() as i16);
            }
            Noise::RnNoise => {
                self.light.process_frame(&mut output, &block.map(f32::from));
                *block = output.map(|s| s.round() as i16);
            }
            Noise::Off => {}
        }
    }
}

/// Scales each sample by where `position` puts it between silent and full.
fn fade(block: &mut [i16; BLOCK], position: impl Fn(usize) -> usize) {
    for (i, sample) in block.iter_mut().enumerate() {
        *sample = (i32::from(*sample) * position(i) as i32 / (BLOCK as i32 - 1)) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generated noise, the same in every run.
    struct Random(u32);

    impl Random {
        fn block(&mut self, amplitude: i32) -> [i16; BLOCK] {
            std::array::from_fn(|_| {
                self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((self.0 >> 16) as i32 % amplitude) as i16
            })
        }
    }

    fn energy(block: &[i16]) -> f64 {
        block.iter().map(|&s| f64::from(s) * f64::from(s)).sum()
    }

    fn speech(noise: bool) -> Speech {
        Speech::new(Arc::new(AtomicBool::new(noise)))
    }

    #[test]
    fn sound_is_cut_into_blocks_without_loss() {
        let mut blocks = Blocks::default();
        let sound: Vec<i16> = (0..2000).collect();
        let mut got = Vec::new();
        for piece in sound.chunks(333) {
            blocks.push(piece, |block| got.extend_from_slice(block));
        }
        assert_eq!(got.len(), 4 * BLOCK);
        assert_eq!(got, sound[..4 * BLOCK]);
    }

    #[test]
    fn the_reference_is_the_played_sound_in_order() {
        let mut echo = Echo::default();
        echo.played(&[7; BLOCK * 2]);
        assert_eq!(echo.take().unwrap()[0], 7);
        assert_eq!(echo.take().unwrap()[0], 7);
        assert!(echo.take().is_none());
        echo.played(&[1; BLOCK * (HELD + 3)]);
        assert_eq!(echo.played.len(), HELD);
    }

    /// Energy of generated steady noise after the chain, over the fourth second.
    fn noise_left(remove: bool) -> f64 {
        let (mut chain, mut random) = (speech(remove), Random(1));
        let mut left = 0.0;
        for at in 0..400 {
            let mut block = random.block(2000);
            chain.process(&mut block);
            if at >= 300 {
                left += energy(&block);
            }
        }
        left
    }

    #[test]
    fn steady_noise_is_removed_unless_switched_off() {
        let (removed, kept) = (noise_left(true), noise_left(false));
        assert!(removed * 20.0 < kept, "removed {removed:e}, kept {kept:e}");
    }

    /// Noise whose level changes like the syllables of a voice, different for every `seed`.
    fn talk(seed: u64, blocks: usize) -> Vec<[i16; BLOCK]> {
        let mut state = seed;
        let mut next = move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (state >> 48) as i16
        };
        let mut volume = 0;
        (0..blocks)
            .map(|i| {
                if i % 15 == 0 {
                    volume = [0, 1, 4, 16][(next() as u16 >> 14) as usize];
                }
                std::array::from_fn(|_| ((i32::from(next()) * volume) / 64) as i16)
            })
            .collect()
    }

    /// The verdict on an echo after `sent` went out while `played` was heard.
    fn judged(faults: &mut Faults, played: &[[i16; BLOCK]], sent: &[[i16; BLOCK]]) -> bool {
        for (far, near) in played.iter().zip(sent) {
            faults.played(far);
            faults.block(near, near);
        }
        faults.echo
    }

    #[test]
    fn what_comes_back_is_an_echo_and_another_voice_is_not() {
        let (far, other) = (talk(1, JUDGED), talk(99, JUDGED));
        let mut late = vec![[0; BLOCK]; 12];
        late.extend(far.iter().take(JUDGED - 12).map(|b| b.map(|s| s / 4)));
        let mut faults = Faults::default();
        assert!(judged(&mut faults, &far, &late));
        // A silent other side says nothing, so the verdict stays.
        assert!(judged(&mut faults, &[[0; BLOCK]; JUDGED], &other));
        assert!(!judged(&mut faults, &far, &other));
        assert!(!judged(&mut faults, &far, &[[0; BLOCK]; JUDGED]));
    }

    /// Through the whole chain, as a call feeds it: all which was played first, then the blocks of
    /// the microphone, both in pieces of `piece` blocks. The microphone hears `echo`: noise of its
    /// own with the level of what was played 6 blocks before, which no canceller can take out.
    fn call(piece: usize, early: usize) -> bool {
        let far = talk(1, 3 * JUDGED);
        let mut state = 7u64;
        let echo: Vec<_> = (0..far.len())
            .map(|i| {
                let mut block: [i16; BLOCK] = std::array::from_fn(|_| {
                    state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    (state >> 48) as i16
                });
                let wanted = if i < 6 { -90.0 } else { level(&far[i - 6]) };
                let gain = 10f32.powf((wanted - 6.0 - level(&block)) / 20.0);
                block.iter_mut().for_each(|s| *s = (f32::from(*s) * gain) as i16);
                block
            })
            .collect();
        let mut speech = Speech::new(Arc::new(AtomicBool::new(false)));
        // The speaker may have started before the microphone.
        (0..early).for_each(|_| speech.heard(&[0; BLOCK]));
        for (played, heard) in far.chunks(piece).zip(echo.chunks(piece)) {
            played.iter().for_each(|block| speech.heard(block));
            heard.iter().for_each(|&(mut block)| speech.process(&mut block));
        }
        speech.faults().echo
    }

    #[test]
    fn an_echo_is_found_however_long_the_pieces_of_sound_are() {
        for (piece, early) in [(1, 0), (2, 0), (4, 0), (17, 0), (2, 20)] {
            assert!(call(piece, early), "pieces of {piece} blocks, {early} played early");
        }
    }

    #[test]
    fn a_microphone_at_its_limit_is_overdriven() {
        let mut faults = Faults::default();
        let (quiet, loud) = ([100; BLOCK], [i16::MIN; BLOCK]);
        for i in 0..JUDGED {
            let block = if i % 40 == 0 { &loud } else { &quiet };
            faults.block(block, block);
        }
        assert!(faults.overdriven);
        for i in 0..JUDGED {
            let block = if i == 0 { &loud } else { &quiet };
            faults.block(block, block);
        }
        assert!(!faults.overdriven);
    }

    #[test]
    fn the_echo_of_the_speaker_is_taken_out() {
        let (mut chain, mut random) = (speech(false), Random(2));
        // The microphone hears the speaker 40 ms late and half as loud.
        let mut room = VecDeque::from(vec![[0; BLOCK]; 4]);
        let (mut echo, mut left) = (0.0, 0.0);
        for at in 0..800 {
            // Far-end sound which comes and goes, as speech does.
            let far = random.block(if at / 30 % 3 == 2 { 200 } else { 8000 });
            chain.heard(&far);
            room.push_back(far.map(|s| s / 2));
            let mut block = room.pop_front().unwrap();
            let before = energy(&block);
            chain.process(&mut block);
            if at >= 600 {
                echo += before;
                left += energy(&block);
            }
        }
        assert!(left * 30.0 < echo, "echo {echo:e}, left {left:e}");
    }

    #[test]
    fn switching_the_noise_removal_does_not_click() {
        let wanted = Arc::new(AtomicBool::new(false));
        let mut chain = Speech::new(wanted.clone());
        let (mut last, mut largest) = (0, 0);
        for at in 0..300 {
            if at % 50 == 25 {
                wanted.fetch_xor(true, Relaxed);
            }
            let mut block: [i16; BLOCK] = std::array::from_fn(|i| {
                let t = (at * BLOCK + i) as f32 / 48_000.0;
                (6000.0 * (t * 220.0 * std::f32::consts::TAU).sin()) as i16
            });
            chain.remove_noise(&mut block);
            for sample in block {
                largest = largest.max((i32::from(sample) - last).abs());
                last = i32::from(sample);
            }
        }
        // The tone itself rises by at most 173 from one sample to the next.
        assert!(largest < 600, "step of {largest}");
    }

    #[test]
    fn only_a_lasting_overload_makes_the_chain_cheaper() {
        let mut cost = Cost::default();
        let mut run = |blocks, took| (0..blocks).filter(|_| cost.too_much(took)).count();
        let (slow, fast) = (BUDGET * 2, BUDGET / 2);
        assert_eq!(run(WINDOW, slow), 0);
        assert_eq!(run(WINDOW, fast), 0);
        assert_eq!(run(WINDOW, slow), 0);
        assert_eq!(run(WINDOW, slow), 1);
    }
}
