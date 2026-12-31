//! Lanes for a plugin's settings. A plugin is given a lane's value at marks
//! [`PLUGIN_GRID`] samples apart on the timeline, each at its place inside the
//! block, and the value where playing starts or jumps to at the block's start.
//! As the marks do not depend on how the audio is cut into blocks, an export
//! gives a plugin the same values on the same samples as playing does.

use crate::graph::{Curve, FxNode};

/// Samples between the marks where a plugin is given an automated setting.
pub const PLUGIN_GRID: usize = 64;

/// One automated setting of a plugin.
pub(crate) struct PluginCurve {
    /// The plugin's place in its strip, and the setting's in the plugin's list.
    pub fx: usize,
    pub setting: usize,
    pub curve: Curve,
    /// Samples between a timeline position and the sound the plugin is given
    /// for it, because of plugin delay before it.
    pub lag: i64,
    /// Where the next block starts if nothing jumps.
    next: i64,
    /// The height last given, so that one that stays is not given again.
    last: f32,
}

impl PluginCurve {
    pub fn new(fx: usize, setting: usize, curve: Curve) -> Self {
        PluginCurve { fx, setting, curve, lag: 0, next: i64::MIN, last: f32::NAN }
    }

    /// Gives the plugin what the lane holds for the `frames` samples from
    /// `position`. `frames` is 0 while standing still.
    pub fn deliver(&mut self, node: &mut FxNode, position: i64, frames: usize) {
        let Some(effect) = node.effect.as_mut().filter(|_| !node.bypass) else {
            // Given the value again once it plays.
            self.next = i64::MIN;
            return;
        };
        let grid = PLUGIN_GRID as i64;
        let jumped = position != self.next;
        if jumped {
            self.last = self.curve.at(position - self.lag);
            effect.automate(0, self.setting, self.last);
        }
        let mut mark = position.div_euclid(grid) * grid;
        if mark < position || jumped {
            mark += grid;
        }
        let end = position + frames as i64;
        while mark < end {
            let height = self.curve.at(mark - self.lag);
            if height != self.last {
                self.last = height;
                effect.automate((mark - position) as usize, self.setting, height);
            }
            mark += grid;
        }
        self.next = end;
    }
}
