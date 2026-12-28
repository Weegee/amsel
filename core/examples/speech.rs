// SPDX-License-Identifier: GPL-3.0-or-later
//! Sends a recording through the speech chain and measures it, for docs/development/speech.md.
//! All files are raw sound: 48 kHz, mono, 16 bit, little endian.

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use amsel_core::speech::{BLOCK, Noise, Speech};

const USAGE: &str = "Usage: speech [--paced] STAGE MICROPHONE CLEANED [SPEAKER]
STAGE is deep, light, off or auto, which steps down as a call does.
SPEAKER is what the speaker played meanwhile, for the echo canceller.
--paced takes 10 ms per block as a call does, so that the processor may slow down.";

fn read(path: &str) -> std::io::Result<Vec<i16>> {
    let bytes = std::fs::read(path)?;
    Ok(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let paced = args.first().is_some_and(|a| a == "--paced");
    if paced {
        args.remove(0);
    }
    let (stage, files) = match &args[..] {
        [stage, files @ ..] if (2..=3).contains(&files.len()) => (stage.as_str(), files),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut speech = Speech::new(Arc::new(AtomicBool::new(true)));
    match stage {
        "deep" => speech.hold(Noise::DeepFilter),
        "light" => speech.hold(Noise::RnNoise),
        "off" => speech.hold(Noise::Off),
        "auto" => {}
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    match clean(&mut speech, files, paced) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("speech: error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn clean(speech: &mut Speech, files: &[String], paced: bool) -> std::io::Result<()> {
    let microphone = read(&files[0])?;
    let speaker = files.get(2).map(|f| read(f)).transpose()?.unwrap_or_default();
    let mut speaker = speaker.chunks_exact(BLOCK);
    let (mut out, mut took) = (Vec::new(), Vec::new());
    let begin = Instant::now();
    for (at, block) in microphone.chunks_exact(BLOCK).enumerate() {
        if paced {
            let due = begin + Duration::from_millis(10) * at as u32;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        let mut block: [i16; BLOCK] = block.try_into().unwrap_or([0; BLOCK]);
        let start = Instant::now();
        // Without a recording of the speaker it plays silence, as in a call.
        let played = speaker.next().and_then(|s| s.try_into().ok()).unwrap_or([0; BLOCK]);
        speech.heard(&played);
        speech.process(&mut block);
        took.push(start.elapsed());
        out.extend(block.iter().flat_map(|s: &i16| s.to_le_bytes()));
    }
    std::fs::write(&files[1], out)?;
    if took.is_empty() {
        return Err(std::io::Error::other("the recording is shorter than one block"));
    }
    let mean = took.iter().sum::<Duration>() / took.len() as u32;
    took.sort();
    let late = took[took.len() * 99 / 100];
    println!(
        "{} blocks, mean {} µs, 99 % within {} µs, stage at the end {:?}",
        took.len(),
        mean.as_micros(),
        late.as_micros(),
        speech.stage()
    );
    Ok(())
}
