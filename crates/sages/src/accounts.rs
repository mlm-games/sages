use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use sages_protocol::ProtocolKind;
use serde::{Deserialize, Serialize};

fn default_protocol() -> ProtocolKind {
    ProtocolKind::Matrix
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StoredAccount {
    pub id: String,
    pub user_id: String,
    pub homeserver: String,
    #[serde(default = "default_protocol")]
    pub protocol: ProtocolKind,
    pub added_at_ms: u64,
    #[serde(default = "share_history_default")]
    pub share_history_on_invite: bool,
    #[serde(default)]
    pub room_privacy: HashMap<String, RoomPrivacy>,
    #[serde(default = "token_valid_default")]
    pub token_valid: bool,
}

fn token_valid_default() -> bool {
    true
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

fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

pub fn load_accounts(base: &Path) -> AccountsFile {
    use game_utils::storage::{FsStorage, Storage};
    let path = accounts_file_path(base);
    let parse = |bytes: &[u8]| serde_json::from_slice::<AccountsFile>(bytes);
    if let Ok(Some(bytes)) = FsStorage.read(&path)
        && let Ok(file) = parse(&bytes)
    {
        return file;
    }
    if let Ok(Some(bytes)) = FsStorage.read(&bak_path(&path))
        && let Ok(file) = parse(&bytes)
    {
        log::warn!("accounts.json corrupt; recovered from backup");
        return file;
    }
    AccountsFile::default()
}

pub fn save_accounts(base: &Path, file: &AccountsFile) {
    use game_utils::storage::{FsStorage, Storage};
    let path = accounts_file_path(base);
    if let Some(parent) = path.parent() {
        let _ = FsStorage.create_dir_all(parent);
    }
    match serde_json::to_string_pretty(file) {
        Ok(text) => {
            if FsStorage.exists(&path) {
                let _ = FsStorage.copy(&path, &bak_path(&path));
            }
            let tmp = path.with_extension("tmp");
            if let Err(e) = FsStorage
                .write(&tmp, text.as_bytes())
                .and_then(|()| FsStorage.rename(&tmp, &path))
            {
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

pub fn adopt_orphan_sessions(base: &Path) {
    use game_utils::storage::{FsStorage, Storage};
    let mut file = load_accounts(base);
    if file.active_id.is_some() || !file.accounts.is_empty() {
        return;
    }
    let accounts_root = base.join("accounts");
    let Ok(entries) = FsStorage.read_dir(&accounts_root) else {
        return;
    };
    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(id) = name.strip_suffix(".session.json") else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let dir = account_store_dir(base, id);
        let Some(stored) = sages_core::read_stored_session(&dir) else {
            continue;
        };
        file.accounts.push(StoredAccount {
            id: id.to_string(),
            user_id: stored.user_id,
            homeserver: stored.homeserver,
            protocol: ProtocolKind::Matrix,
            added_at_ms: 0,
            share_history_on_invite: true,
            room_privacy: HashMap::new(),
            token_valid: true,
        });
        file.active_id = Some(id.to_string());
        save_accounts(base, &file);
        return;
    }
}

fn simple_uuid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Move the single pre-multi-account session (stores directly in the base
/// dir + sibling `<name>.session.json`) into `accounts/sages_legacy/` so it
/// shows up as a regular account. Runs once; a no-op when accounts.json
/// already exists or there is no legacy session.
pub fn migrate_legacy(base: &Path) -> Option<()> {
    use game_utils::storage::{FsStorage, Storage};
    let accounts_path = accounts_file_path(base);
    if FsStorage.exists(&accounts_path) {
        return None;
    }
    let dir_name = base.file_name()?.to_str()?.to_owned();
    let legacy_session = base.parent()?.join(format!("{dir_name}.session.json"));
    if !FsStorage.exists(&legacy_session) {
        return None;
    }

    let accounts_root = base.join("accounts");
    let legacy_dir = accounts_root.join("sages_legacy");
    if let Err(e) = FsStorage.create_dir_all(&legacy_dir) {
        log::error!(
            "legacy migration: cannot create {}: {e}",
            legacy_dir.display()
        );
        return None;
    }

    let entries = match FsStorage.read_dir(base) {
        Ok(entries) => entries,
        Err(e) => {
            log::error!("legacy migration: cannot read {}: {e}", base.display());
            return None;
        }
    };
    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if matches!(name, "accounts" | "accounts.json" | "settings.json") {
            continue;
        }
        let target = legacy_dir.join(path.file_name().unwrap());
        if let Err(e) = FsStorage.rename(&path, &target) {
            log::error!(
                "legacy migration: cannot move {} -> {}: {e}",
                path.display(),
                target.display()
            );
        }
    }

    let migrated_session = accounts_root.join("sages_legacy.session.json");
    if let Err(e) = FsStorage.rename(&legacy_session, &migrated_session) {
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
            protocol: ProtocolKind::Matrix,
            added_at_ms: 0,
            share_history_on_invite: true,
            room_privacy: HashMap::new(),
            token_valid: true,
        }],
        active_id: Some("sages_legacy".to_string()),
    };
    save_accounts(base, &file);
    Some(())
}
