// SPDX-License-Identifier: GPL-3.0-or-later
//! The seam for the speech chain (echo, noise, loudness): the microphone passes through here in
//! blocks of 10 ms at 48 kHz mono, and what the speaker plays is kept beside it as the echo
//! reference. Nothing is done to the sound yet.

use std::collections::VecDeque;

/// Samples in one block: 10 ms at 48 kHz.
pub const BLOCK: usize = 480;
/// Blocks of the played sound kept for the echo canceller to come: 300 ms.
const HELD: usize = 30;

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

/// What the speaker played last.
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

    /// The oldest block not yet used, silence if the speaker was quiet.
    pub fn next(&mut self) -> [i16; BLOCK] {
        self.played.pop_front().unwrap_or([0; BLOCK])
    }
}

/// What happens to the microphone before it is encoded.
pub trait Chain: Send {
    fn process(&mut self, block: &mut [i16; BLOCK], reference: &[i16; BLOCK]);
}

/// Changes nothing.
pub struct Untouched;

impl Chain for Untouched {
    fn process(&mut self, _block: &mut [i16; BLOCK], _reference: &[i16; BLOCK]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(echo.next()[0], 7);
        assert_eq!(echo.next()[0], 7);
        assert_eq!(echo.next()[0], 0);
        echo.played(&[1; BLOCK * (HELD + 3)]);
        assert_eq!(echo.played.len(), HELD);
    }
}
