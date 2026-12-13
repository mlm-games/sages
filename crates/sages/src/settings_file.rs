use std::path::{Path, PathBuf};

use game_utils::storage::{FsStorage, Storage};

use crate::settings::Settings;

pub fn settings_path() -> PathBuf {
    crate::store::base_store_dir().join("settings.json")
}

pub fn load_settings() -> Settings {
    load_settings_from(&settings_path())
}

pub fn load_settings_from(path: &Path) -> Settings {
    let Some(bytes) = FsStorage.read(path).ok().flatten() else {
        return Settings::default();
    };
    let raw = String::from_utf8_lossy(&bytes);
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
    if let Some(parent) = path.parent() {
        let _ = FsStorage.create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if FsStorage.write(&tmp, json.as_bytes()).is_ok() {
        let _ = FsStorage.rename(&tmp, path);
    } else {
        let _ = FsStorage.write(path, json.as_bytes());
    }
}
