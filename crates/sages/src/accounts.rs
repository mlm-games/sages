use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct StoredAccount {
    pub id: String,
    pub user_id: String,
    pub homeserver: String,
    pub added_at_ms: u64,
    #[serde(default = "share_history_default")]
    pub share_history_on_invite: bool,
    #[serde(default)]
    pub room_privacy: HashMap<String, RoomPrivacy>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub struct RoomPrivacy {
    pub read_receipts: Option<bool>,
    pub typing: Option<bool>,
}

fn share_history_default() -> bool {
    true
}

#[derive(Serialize, Deserialize, Default)]
pub struct AccountsFile {
    pub accounts: Vec<StoredAccount>,
    pub active_id: Option<String>,
}

pub fn accounts_file_path(base: &Path) -> PathBuf {
    base.join("accounts.json")
}

#[cfg(target_family = "wasm")]
const ACCOUNTS_KEY: &str = "sages:accounts.json";

pub fn load_accounts(base: &Path) -> AccountsFile {
    #[cfg(target_family = "wasm")]
    {
        let _ = base;
        let Some(text) = crate::platform::storage_get(ACCOUNTS_KEY) else {
            return AccountsFile::default();
        };
        return serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!("corrupt accounts.json, resetting: {e}");
            AccountsFile::default()
        });
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let path = accounts_file_path(base);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return AccountsFile::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!("corrupt accounts.json, resetting: {e}");
            AccountsFile::default()
        })
    }
}

pub fn save_accounts(base: &Path, file: &AccountsFile) {
    #[cfg(target_family = "wasm")]
    {
        let _ = base;
        if let Ok(text) = serde_json::to_string_pretty(file) {
            crate::platform::storage_set(ACCOUNTS_KEY, &text);
        }
        return;
    }
    let path = accounts_file_path(base);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match serde_json::to_string_pretty(file) {
        Ok(text) => {
            let tmp = path.with_extension("tmp");
            if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path)) {
                log::error!("failed to write accounts.json: {e}");
            }
        }
        Err(e) => log::error!("failed to serialize accounts.json: {e}"),
    }
}

pub fn account_store_dir(base: &Path, id: &str) -> PathBuf {
    base.join("accounts").join(id)
}

pub fn new_account_id() -> String {
    let t = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("acct_{t}_{}_{}", simple_uuid(), simple_uuid())
}

fn simple_uuid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Move the single pre-multi-account session (stores directly in the base
/// dir + sibling `<name>.session.json`) into `accounts/sages_legacy/` so it
/// shows up as a regular account. Runs once; a no-op when accounts.json
/// already exists or there is no legacy session.
pub fn migrate_legacy(base: &Path) -> Option<()> {
    let accounts_path = accounts_file_path(base);
    if accounts_path.exists() {
        return None;
    }
    let dir_name = base.file_name()?.to_str()?.to_owned();
    let legacy_session = base.parent()?.join(format!("{dir_name}.session.json"));
    if !legacy_session.exists() {
        return None;
    }

    let accounts_root = base.join("accounts");
    let legacy_dir = accounts_root.join("sages_legacy");
    if let Err(e) = std::fs::create_dir_all(&legacy_dir) {
        log::error!(
            "legacy migration: cannot create {}: {e}",
            legacy_dir.display()
        );
        return None;
    }

    let entries = match std::fs::read_dir(base) {
        Ok(entries) => entries,
        Err(e) => {
            log::error!("legacy migration: cannot read {}: {e}", base.display());
            return None;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some("accounts") {
            continue;
        }
        let target = legacy_dir.join(entry.file_name());
        if let Err(e) = std::fs::rename(&path, &target) {
            log::error!(
                "legacy migration: cannot move {} -> {}: {e}",
                path.display(),
                target.display()
            );
        }
    }

    let migrated_session = accounts_root.join("sages_legacy.session.json");
    if let Err(e) = std::fs::rename(&legacy_session, &migrated_session) {
        log::error!(
            "legacy migration: cannot move session file {}: {e}",
            legacy_session.display()
        );
        return None;
    }

    let stored = sages_core::read_stored_session(&legacy_dir)?;
    let file = AccountsFile {
        accounts: vec![StoredAccount {
            id: "sages_legacy".to_string(),
            user_id: stored.user_id,
            homeserver: stored.homeserver,
            added_at_ms: 0,
            share_history_on_invite: true,
            room_privacy: HashMap::new(),
        }],
        active_id: Some("sages_legacy".to_string()),
    };
    save_accounts(base, &file);
    Some(())
}
