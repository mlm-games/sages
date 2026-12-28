use std::path::{Path, PathBuf};

use game_utils::save_store::SaveStore;

use crate::settings::Settings;

pub fn settings_path() -> PathBuf {
    crate::store::base_store_dir().join("settings.json")
}

pub fn load_settings() -> Settings {
    load_settings_from(&settings_path())
}

fn store_for(path: &Path) -> SaveStore {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".to_owned());
    SaveStore::new(dir, name)
        .with_validator(|bytes| serde_json::from_slice::<Settings>(bytes).is_ok())
}

pub fn load_settings_from(path: &Path) -> Settings {
    let result = store_for(path).load(
        &|bytes| serde_json::from_slice::<Settings>(bytes).is_ok(),
        &[],
    );
    if result.recovered_from.is_some() {
        log::warn!("settings.json corrupt; recovered from backup");
    }
    result
        .data
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) {
    save_settings_to(&settings_path(), settings);
}

pub fn save_settings_to(path: &Path, settings: &Settings) {
    let Ok(json) = serde_json::to_string_pretty(settings) else {
        return;
    };
    if let Err(error) = store_for(path).write(json.as_bytes()) {
        log::warn!("failed to save settings: {error}");
    }
}
