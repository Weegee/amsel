// SPDX-License-Identifier: GPL-3.0-or-later
//! Microphone and speaker through AAudio. The kind of stream asks the device for its own echo
//! cancellation and for the volume of a call.

use std::sync::mpsc::{RecvTimeoutError, Sender as Outlet, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use amsel_core::media::{Audio, Play, Record};
use anyhow::Result;
use ndk::audio::{
    AudioCallbackResult, AudioContentType, AudioDirection, AudioFormat, AudioInputPreset,
    AudioPerformanceMode, AudioStream, AudioStreamBuilder, AudioUsage,
};

use crate::codec::held;

const RATE: i32 = 48_000;

enum Order {
    /// A device has gone or came: open the streams again, on what the system now takes.
    Again,
    Microphone(Option<String>),
    Speaker(Option<String>),
    Stop,
}

#[derive(Default)]
pub struct Devices {
    /// Sends a ticking tone instead of the microphone, for tests.
    tone: bool,
    running: Mutex<Option<(Outlet<Order>, JoinHandle<()>)>>,
}

/// A short tone every half second, from the sample at `at` on.
fn tick(at: u64) -> i16 {
    let in_step = at % 24_000;
    if in_step >= 4_800 {
        return 0;
    }
    (12_000.0 * (in_step as f64 * 880.0 * std::f64::consts::TAU / f64::from(RATE)).sin()) as i16
}

fn stream(
    direction: AudioDirection,
    device: Option<&String>,
    orders: &Outlet<Order>,
    mut each: impl FnMut(&mut [i16]) + Send + 'static,
) -> Result<AudioStream> {
    let orders = orders.clone();
    let builder = AudioStreamBuilder::new()?
        .direction(direction)
        .sample_rate(RATE)
        .channel_count(1)
        .format(AudioFormat::PCM_I16)
        .performance_mode(AudioPerformanceMode::LowLatency)
        .usage(AudioUsage::VoiceCommunication)
        .content_type(AudioContentType::Speech)
        .input_preset(AudioInputPreset::VoiceCommunication)
        // 0 is what the system chooses.
        .device_id(device.and_then(|d| d.parse().ok()).unwrap_or(0))
        .data_callback(Box::new(move |_, data, frames| {
            // SAFETY: the system hands out this many samples of 16 bits, one channel each.
            each(unsafe { std::slice::from_raw_parts_mut(data.cast::<i16>(), frames.max(0) as usize) });
            AudioCallbackResult::Continue
        }))
        .error_callback(Box::new(move |_, _| {
            let _ = orders.send(Order::Again);
        }));
    let stream = builder.open_stream()?;
    stream.request_start()?;
    Ok(stream)
}

impl Devices {
    pub fn new(tone: bool) -> Self {
        Self { tone, running: Mutex::default() }
    }
}

impl Audio for Devices {
    fn start(&self, mut record: Record, play: Play, microphone: Option<String>, speaker: Option<String>) {
        self.stop();
        let (orders, inlet) = channel();
        let (own, tone) = (orders.clone(), self.tone);
        let (mut microphone, mut speaker) = (microphone, speaker);
        let work = move || {
            let play = Arc::new(Mutex::new(play));
            let mut ticks = 0u64;
            let begun = Instant::now();
            let mut spare = None;
            if !tone {
                spare = Some(Arc::new(Mutex::new(record)));
                record = Box::new(|_| {});
            }
            loop {
                // Both are closed before others are opened; without a device the call stays silent.
                let output = play.clone();
                let _out = stream(AudioDirection::Output, speaker.as_ref(), &own, move |sound| {
                    (held(&output))(sound);
                });
                let _in = spare.clone().map(|record| {
                    stream(AudioDirection::Input, microphone.as_ref(), &own, move |sound| {
                        (held(&record))(sound);
                    })
                });
                let missing = _out.is_err() || _in.as_ref().is_some_and(|i| i.is_err());
                let order = loop {
                    let wait = match (tone, missing) {
                        (true, _) => Duration::from_millis(10),
                        (false, true) => Duration::from_secs(2),
                        (false, false) => Duration::from_secs(3600),
                    };
                    match inlet.recv_timeout(wait) {
                        Ok(order) => break order,
                        Err(RecvTimeoutError::Disconnected) => break Order::Stop,
                        Err(RecvTimeoutError::Timeout) if tone => {
                            let due = (begun.elapsed().as_micros() as u64) * 48 / 1000;
                            let sound: Vec<i16> = (ticks..due).map(tick).collect();
                            ticks = due;
                            record(&sound);
                        }
                        Err(RecvTimeoutError::Timeout) if missing => break Order::Again,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                };
                match order {
                    Order::Again => {}
                    Order::Microphone(device) => microphone = device,
                    Order::Speaker(device) => speaker = device,
                    Order::Stop => return,
                }
            }
        };
        if let Ok(thread) = std::thread::Builder::new().name("sound".into()).spawn(work) {
            *held(&self.running) = Some((orders, thread));
        }
    }

    fn choose_microphone(&self, node: Option<String>) {
        if let Some((orders, _)) = &*held(&self.running) {
            let _ = orders.send(Order::Microphone(node));
        }
    }

    fn choose_speaker(&self, node: Option<String>) {
        if let Some((orders, _)) = &*held(&self.running) {
            let _ = orders.send(Order::Speaker(node));
        }
    }

    fn stop(&self) {
        let running = held(&self.running).take();
        if let Some((orders, thread)) = running {
            let _ = orders.send(Order::Stop);
            let _ = thread.join();
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        self.stop();
    }
}
