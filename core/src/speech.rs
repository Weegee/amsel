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

/// The chain of one call.
pub struct Speech {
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
    /// The next block starts softly, after a change of the stage.
    fade_in: bool,
    cost: Cost,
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
        let active = if wanted.load(Relaxed) { Noise::DeepFilter } else { Noise::Off };
        Speech {
            echo,
            deep: Box::new(dfn3_rs::Denoiser::new()),
            light: DenoiseState::new(),
            loudness,
            wanted,
            best: Noise::DeepFilter,
            active,
            fade_in: false,
            cost: Cost::default(),
        }
    }

    /// Sound the speaker plays, in the order it plays it.
    pub fn heard(&mut self, block: &[i16; BLOCK]) {
        let mut unchanged = [0; BLOCK];
        // Fails only for a block of the wrong size, which the type rules out.
        let _ = self.echo.process_render_i16(block, &mut unchanged);
    }

    /// Cleans one block of the microphone.
    pub fn process(&mut self, block: &mut [i16; BLOCK]) {
        let start = Instant::now();
        let mut out = [0; BLOCK];
        if self.echo.process_capture_i16(block, &mut out).is_ok() {
            *block = out;
        }
        self.remove_noise(block);
        if self.loudness.process_capture_i16(block, &mut out).is_ok() {
            *block = out;
        }
        if self.cost.too_much(start.elapsed()) {
            self.step_down();
        }
    }

    fn step_down(&mut self) {
        self.best = match self.best {
            Noise::DeepFilter => Noise::RnNoise,
            Noise::RnNoise | Noise::Off => Noise::Off,
        };
    }

    /// The stages differ in their delay, so a change goes through silence: the last block of the
    /// old one fades out and the first of the new one fades in, without a click.
    fn remove_noise(&mut self, block: &mut [i16; BLOCK]) {
        let next = if self.wanted.load(Relaxed) { self.best } else { Noise::Off };
        match self.active {
            Noise::DeepFilter => {
                let input: [f32; BLOCK] = std::array::from_fn(|i| f32::from(block[i]) / 32768.0);
                let mut output = [0.0; BLOCK];
                self.deep.process(&input, &mut output);
                *block = std::array::from_fn(|i| (output[i] * 32768.0) as i16);
            }
            Noise::RnNoise => {
                let input: [f32; BLOCK] = std::array::from_fn(|i| f32::from(block[i]));
                let mut output = [0.0; BLOCK];
                self.light.process_frame(&mut output, &input);
                *block = std::array::from_fn(|i| output[i] as i16);
            }
            Noise::Off => {}
        }
        if std::mem::take(&mut self.fade_in) {
            fade(block, |i| i);
        }
        if next != self.active {
            fade(block, |i| BLOCK - 1 - i);
            if next == Noise::DeepFilter {
                self.deep.reset();
            }
            self.active = next;
            self.fade_in = true;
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

    /// Measures the cost per block and the delay; run it with `--release --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cost_and_delay_of_the_chain() {
        let tone = |at: usize| -> [i16; BLOCK] {
            std::array::from_fn(|i| {
                let t = (at * BLOCK + i) as f32 / 48_000.0;
                let voice: f32 = (1..8).map(|h| (t * 140.0 * h as f32 * std::f32::consts::TAU).sin() / h as f32).sum();
                (4000.0 * voice * (t * 4.0 * std::f32::consts::TAU).sin().max(0.0)) as i16
            })
        };
        for stage in [Noise::DeepFilter, Noise::RnNoise, Noise::Off] {
            let (mut chain, mut random) = (speech(stage != Noise::Off), Random(3));
            (chain.best, chain.active) = (stage, stage);
            let mut took: Vec<Duration> = (0..3000)
                .map(|at| {
                    let far = random.block(8000);
                    let noise = random.block(1000);
                    let mut block = tone(at);
                    block.iter_mut().zip(noise).zip(far).for_each(|((s, n), f)| *s = s.saturating_add(n + f / 8));
                    let start = Instant::now();
                    chain.heard(&far);
                    chain.process(&mut block);
                    start.elapsed()
                })
                .collect();
            // A stepped down chain would measure something else.
            let kept = chain.best == stage;
            took.sort();
            let mean = took.iter().sum::<Duration>() / took.len() as u32;
            println!("{stage:?}: mean {mean:?}, 99th percentile {:?}, kept its stage: {kept}", took[took.len() * 99 / 100]);
        }
        // Delay of everything but the noise removal, from the best match of output and input.
        let mut chain = speech(false);
        let mut random = Random(4);
        let (mut input, mut output) = (Vec::new(), Vec::new());
        for _ in 0..200 {
            let mut block = random.block(4000);
            input.extend(block.map(f64::from));
            chain.process(&mut block);
            output.extend(block.map(f64::from));
        }
        let delay = (0..2400)
            .max_by_key(|&d| input.iter().skip(48_000).zip(output.iter().skip(48_000 + d)).map(|(a, b)| a * b).sum::<f64>() as i64)
            .unwrap_or(0);
        println!("delay without noise removal {delay} samples, DeepFilterNet adds {}", dfn3_rs::ALGORITHM_DELAY);
    }
}
