//! Starting a crashed plugin again without being asked, but not one that keeps
//! crashing.

use ld_core::FxId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A plugin that stops again within this long of being started again by itself
/// is left for the user to restart.
const AGAIN_AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(super) struct PluginRestarts(HashMap<FxId, Instant>);

impl PluginRestarts {
    /// Whether to start a stopped plugin again now. Counts it if so.
    pub(super) fn allow(&mut self, id: FxId, now: Instant) -> bool {
        let lately = self.0.get(&id).is_some_and(|&then| now.saturating_duration_since(then) < AGAIN_AFTER);
        if !lately {
            self.0.insert(id, now);
        }
        !lately
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_is_started_again_once_and_not_in_a_loop() {
        let mut restarts = PluginRestarts::default();
        let start = Instant::now();
        assert!(restarts.allow(FxId(1), start));
        assert!(!restarts.allow(FxId(1), start + Duration::from_secs(10)), "it crashed again at once");
        assert!(restarts.allow(FxId(2), start + Duration::from_secs(10)), "another has its own turn");
        assert!(restarts.allow(FxId(1), start + AGAIN_AFTER), "long after, it is tried again");
    }
}
