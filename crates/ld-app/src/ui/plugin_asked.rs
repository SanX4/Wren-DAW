//! Making a plugin again when it asks to be restarted.
//!
//! CLAP plugins ask for this when something about them changes that the host
//! cannot follow while they run, such as their delay or their ports. It is done
//! only when nothing plays or records, as the plugin is silent while it loads.
//! A window the plugin had open is opened again.

use super::App;
use ld_vst::PluginStatus;

impl App {
    /// Whether nothing plays, records or counts, which a restart would break.
    fn nothing_running(&self) -> bool {
        !self.playing && self.recording_from.is_none() && !self.practice_state().running && !self.calibrating
    }

    pub(super) fn restart_plugins_that_ask(&mut self) {
        let idle = self.nothing_running();
        let open: Vec<_> = self
            .session
            .project
            .fx_slots()
            .filter(|slot| matches!(self.plugins.status(slot), PluginStatus::Running { window_open: true, .. }))
            .map(|slot| slot.id)
            .collect();
        let restarted = self.plugins.restart_asked(&mut self.session.project, idle);
        if restarted.is_empty() {
            return;
        }
        // What was read from them on the way is the user's, if they changed it.
        self.note_plugin_changes();
        if let Some(id) = restarted.into_iter().find(|id| open.contains(id)) {
            self.window_wanted = Some(id);
        }
    }
}
