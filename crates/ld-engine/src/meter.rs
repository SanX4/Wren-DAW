use std::sync::atomic::{AtomicU32, Ordering};

/// Peak level of a strip, written by the audio thread and drained by the UI.
#[derive(Default)]
pub struct Meter {
    // Bit patterns of non-negative floats order the same way as the floats, so
    // an integer `fetch_max` keeps the highest peak.
    left: AtomicU32,
    right: AtomicU32,
}

impl Meter {
    pub(crate) fn push(&self, left: f32, right: f32) {
        self.left.fetch_max(left.abs().to_bits(), Ordering::Relaxed);
        self.right.fetch_max(right.abs().to_bits(), Ordering::Relaxed);
    }

    /// The highest peaks since the previous call.
    pub fn take(&self) -> (f32, f32) {
        (
            f32::from_bits(self.left.swap(0, Ordering::Relaxed)),
            f32::from_bits(self.right.swap(0, Ordering::Relaxed)),
        )
    }
}
