//! Mixing a file with more than two channels down to stereo.

use symphonia::core::audio::{Channels, Position};

/// A channel at the side or behind sits a little lower than the front pair, and
/// one in the middle is shared between both sides: 3 dB down, as is usual.
const LOWER: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// How much of each channel goes to the left and to the right. No channel is
/// ever left out: what a file calls its bass channel may be anything at all,
/// because plain files are only assumed to be laid out as surround sound.
pub(crate) struct Downmix(Vec<(f32, f32)>);

fn speaker(position: Position) -> (f32, f32) {
    let left = Position::FRONT_LEFT_CENTER
        | Position::REAR_LEFT
        | Position::SIDE_LEFT
        | Position::TOP_FRONT_LEFT
        | Position::TOP_REAR_LEFT
        | Position::TOP_SIDE_LEFT
        | Position::BOTTOM_FRONT_LEFT
        | Position::FRONT_LEFT_WIDE;
    let right = Position::FRONT_RIGHT_CENTER
        | Position::REAR_RIGHT
        | Position::SIDE_RIGHT
        | Position::TOP_FRONT_RIGHT
        | Position::TOP_REAR_RIGHT
        | Position::TOP_SIDE_RIGHT
        | Position::BOTTOM_FRONT_RIGHT
        | Position::FRONT_RIGHT_WIDE;
    if position == Position::FRONT_LEFT {
        (1.0, 0.0)
    } else if position == Position::FRONT_RIGHT {
        (0.0, 1.0)
    } else if left.contains(position) {
        (LOWER, 0.0)
    } else if right.contains(position) {
        (0.0, LOWER)
    } else {
        (LOWER, LOWER)
    }
}

impl Downmix {
    pub(crate) fn new(channels: &Channels) -> Self {
        let mut gains: Vec<(f32, f32)> = match channels {
            // Channels come in the order of their position bits.
            Channels::Positioned(positions) => positions.iter().map(speaker).collect(),
            // With nothing said about where they belong, they take turns.
            other => (0..other.count()).map(|i| if i % 2 == 0 { (1.0, 0.0) } else { (0.0, 1.0) }).collect(),
        };
        // Turned down only as far as it takes for every channel at full scale
        // at once not to clip.
        let (left, right) = gains.iter().fold((0.0, 0.0), |(l, r), g| (l + g.0, r + g.1));
        let loudest = f32::max(left, right).max(1.0);
        for gain in &mut gains {
            *gain = (gain.0 / loudest, gain.1 / loudest);
        }
        Downmix(gains)
    }

    /// One moment of the file as left and right.
    pub(crate) fn frame(&self, samples: &[f32]) -> (f32, f32) {
        self.0.iter().zip(samples).fold((0.0, 0.0), |(l, r), (gain, s)| (l + gain.0 * s, r + gain.1 * s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_with_no_positions_take_turns() {
        let mix = Downmix::new(&Channels::Discrete(4));
        assert_eq!(mix.frame(&[1.0, 0.0, 0.0, 0.0]), (0.5, 0.0));
        assert_eq!(mix.frame(&[0.0, 0.0, 0.0, 1.0]), (0.0, 0.5));
    }
}
