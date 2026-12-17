use std::path::{Path, PathBuf};

use game_utils::storage::{FsStorage, Storage};

use crate::settings::Settings;

pub fn settings_path() -> PathBuf {
    crate::store::base_store_dir().join("settings.json")
}

pub fn load_settings() -> Settings {
    load_settings_from(&settings_path())
}

fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

pub fn load_settings_from(path: &Path) -> Settings {
    if let Ok(Some(bytes)) = FsStorage.read(path)
        && let Ok(s) = serde_json::from_slice::<Settings>(&bytes)
    {
        return s;
    }
    if let Ok(Some(bytes)) = FsStorage.read(&bak_path(path))
        && let Ok(s) = serde_json::from_slice::<Settings>(&bytes)
    {
        log::warn!("settings.json corrupt; recovered from backup");
        return s;
    }
    Settings::default()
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
    if FsStorage.exists(path) {
        let primary_is_valid = FsStorage
            .read(path)
            .ok()
            .flatten()
            .is_some_and(|bytes| serde_json::from_slice::<Settings>(&bytes).is_ok());
        if primary_is_valid {
            let _ = FsStorage.copy(path, &bak_path(path));
        }
    }
    let tmp = path.with_extension("json.tmp");
    if FsStorage.write(&tmp, json.as_bytes()).is_ok() {
        let _ = FsStorage.rename(&tmp, path);
    } else {
        let _ = FsStorage.write(path, json.as_bytes());
    }
}
