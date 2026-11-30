//! Machine settings (not project data), kept in `%APPDATA%\Wren`.
//! Settings from `%APPDATA%\LightDAW`, the folder used before the rename, are
//! copied over the first time.

use ld_engine::PracticeSettings;
use ld_engine::device::OutputChoice;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Play through an ASIO driver instead of Windows audio.
    pub use_asio: bool,
    pub asio_driver: Option<String>,
    /// ASIO buffer size in samples; `None` keeps the size set in the driver.
    pub asio_buffer: Option<u32>,
    /// Windows device names; `None` follows the system default.
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    /// Extra correction that moves recordings earlier, in milliseconds.
    pub record_offset_ms: f32,
    /// The Practice screen's metronome and Speed Trainer.
    pub practice: PracticeSettings,
    /// The project file last opened or saved, offered again at the next start.
    pub last_project: Option<PathBuf>,
}

/// The files kept in the settings folder.
const FILES: [&str; 2] = ["settings.json", "vst3-plugins.json"];

fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let dir = base.join("Wren");
    adopt_old_settings(&base.join("LightDAW"), &dir);
    Some(dir)
}

/// Copies settings from the folder used before the program was renamed, once:
/// only while the new folder does not exist yet. The old folder is left as it
/// was.
fn adopt_old_settings(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    if std::fs::create_dir_all(new).is_err() {
        return;
    }
    for name in FILES {
        let from = old.join(name);
        if from.is_file() {
            let _ = std::fs::copy(&from, new.join(name));
        }
    }
}

fn settings_file() -> Option<PathBuf> {
    Some(data_dir()?.join("settings.json"))
}

impl Settings {
    /// What these settings ask the engine to play through.
    pub fn output_choice(&self) -> OutputChoice<'_> {
        if self.use_asio {
            OutputChoice::Asio { driver: self.asio_driver.as_deref(), buffer: self.asio_buffer }
        } else {
            OutputChoice::Windows(self.output_device.as_deref())
        }
    }

    /// Where the list of installed plugins is kept.
    pub fn plugin_cache() -> Option<PathBuf> {
        Some(data_dir()?.join("vst3-plugins.json"))
    }

    /// Falls back to defaults if the file is absent or unreadable.
    pub fn load() -> Self {
        settings_file()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = settings_file() else { return Ok(()) };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }
}

/// Where recordings of a not-yet-saved project go.
pub fn documents_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join("Documents"))
        .unwrap_or_else(std::env::temp_dir)
        .join("Wren")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_saved_before_asio_still_use_windows_audio() {
        let old = r#"{"output_device":"Speakers","input_device":null,"record_offset_ms":2.5}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.output_choice(), OutputChoice::Windows(Some("Speakers")));
        assert_eq!(settings.record_offset_ms, 2.5);
        assert_eq!(settings.practice, PracticeSettings::default(), "files from before Practice still load");
    }

    #[test]
    fn practice_settings_are_kept() {
        let mut settings = Settings::default();
        settings.practice.bpm = 132.0;
        settings.practice.trainer.enabled = true;
        settings.practice.trainer.unit = ld_engine::practice::StepUnit::Seconds;
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        // A file with only part of the practice settings fills in the rest.
        let partial: Settings = serde_json::from_str(r#"{"practice":{"bpm":90,"trainer":{"every":8}}}"#).unwrap();
        assert_eq!(partial.practice.bpm, 90.0);
        assert_eq!(partial.practice.trainer.every, 8);
        assert_eq!(partial.practice.beats_per_bar, 4);
    }

    #[test]
    fn settings_from_before_the_rename_are_copied_once() {
        let base = std::env::temp_dir().join(format!("wren-settings-{}", std::process::id()));
        let (old, new) = (base.join("LightDAW"), base.join("Wren"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{\"use_asio\":true}").unwrap();
        std::fs::write(old.join("vst3-plugins.json"), "[]").unwrap();
        std::fs::write(old.join("other.txt"), "left alone").unwrap();

        adopt_old_settings(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{\"use_asio\":true}");
        assert_eq!(std::fs::read_to_string(new.join("vst3-plugins.json")).unwrap(), "[]");
        assert!(!new.join("other.txt").exists());
        assert!(old.join("settings.json").exists(), "the old folder is kept");

        // Later changes in the new folder are never overwritten.
        std::fs::write(new.join("settings.json"), "{}").unwrap();
        adopt_old_settings(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn choosing_asio_keeps_the_windows_devices_for_later() {
        let mut settings = Settings {
            output_device: Some("Speakers".into()),
            use_asio: true,
            asio_driver: Some("Interface ASIO".into()),
            asio_buffer: Some(128),
            ..Settings::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        assert_eq!(
            settings.output_choice(),
            OutputChoice::Asio { driver: Some("Interface ASIO"), buffer: Some(128) }
        );
        settings.use_asio = false;
        assert_eq!(settings.output_choice(), OutputChoice::Windows(Some("Speakers")));
    }
}
