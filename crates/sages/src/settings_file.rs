use std::path::{Path, PathBuf};

use crate::settings::Settings;

pub fn settings_path() -> PathBuf {
    crate::store::base_store_dir().join("settings.json")
}

pub fn load_settings() -> Settings {
    load_settings_from(&settings_path())
}

pub fn load_settings_from(path: &Path) -> Settings {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    match serde_json::from_str(&raw) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("settings.json is corrupt ({e}); using defaults");
            Settings::default()
        }
    }
}

pub fn save_settings(settings: &Settings) {
    save_settings_to(&settings_path(), settings);
}

pub fn save_settings_to(path: &Path, settings: &Settings) {
    let Ok(json) = serde_json::to_string_pretty(settings) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &json).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    } else {
        let _ = std::fs::write(path, &json);
    }
}
