use crate::{RoomListEntry, SessionInfo};
use game_utils::storage::{FsStorage, Storage};
use std::path::{Path, PathBuf};
use tracing::{info, warn};

use tracing_subscriber::EnvFilter;
#[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
use tracing_subscriber::fmt;

pub fn ensure_dir(path: &Path) {
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = std::fs::create_dir_all(path);
    }

    #[cfg(target_family = "wasm")]
    {
        let _ = path;
    }
}

static TRACING_INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();

static FILTER_HANDLE: std::sync::OnceLock<
    tracing_subscriber::reload::Handle<tracing_subscriber::EnvFilter, tracing_subscriber::Registry>,
> = std::sync::OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    fn as_str(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TraceLogPacks {
    Sync,
    Timeline,
    Crypto,
    EventCache,
    SendQueue,
    SlidingSync,
    SsoLogin,
    NotificationClient,
    SyncProfiling,
    LatestEvents,
}

impl TraceLogPacks {
    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_lowercase().as_str() {
            "sync" => Some(Self::Sync),
            "timeline" => Some(Self::Timeline),
            "crypto" => Some(Self::Crypto),
            "event_cache" => Some(Self::EventCache),
            "send_queue" => Some(Self::SendQueue),
            "sliding_sync" => Some(Self::SlidingSync),
            "sso_login" => Some(Self::SsoLogin),
            "notification_client" => Some(Self::NotificationClient),
            "sync_profiling" => Some(Self::SyncProfiling),
            "latest_events" => Some(Self::LatestEvents),
            _ => None,
        }
    }
}

impl TraceLogPacks {
    fn targets(self) -> &'static [(&'static str, LogLevel)] {
        match self {
            TraceLogPacks::Sync => &[
                ("matrix_sdk::sliding_sync", LogLevel::Trace),
                ("matrix_sdk::sync", LogLevel::Trace),
            ],
            TraceLogPacks::Timeline => &[("matrix_sdk_ui::timeline", LogLevel::Trace)],
            TraceLogPacks::Crypto => &[
                ("matrix_sdk_crypto", LogLevel::Trace),
                ("matrix_sdk::encryption", LogLevel::Trace),
            ],
            TraceLogPacks::EventCache => &[("matrix_sdk::event_cache", LogLevel::Trace)],
            TraceLogPacks::SendQueue => &[("matrix_sdk::send_queue", LogLevel::Trace)],
            TraceLogPacks::SlidingSync => &[("matrix_sdk::sliding_sync", LogLevel::Trace)],
            TraceLogPacks::SsoLogin => &[("matrix_sdk::authentication::oauth", LogLevel::Trace)],
            TraceLogPacks::NotificationClient => {
                &[("matrix_sdk_ui::notification_client", LogLevel::Trace)]
            }
            TraceLogPacks::SyncProfiling => &[
                ("matrix_sdk::sliding_sync", LogLevel::Trace),
                ("matrix_sdk_base::sliding_sync", LogLevel::Trace),
                ("matrix_sdk_base::response_processors", LogLevel::Trace),
                ("matrix_sdk_crypto", LogLevel::Trace),
                ("matrix_sdk_common::cross_process_lock", LogLevel::Trace),
                ("matrix_sdk_common::deserialized_responses", LogLevel::Trace),
            ],
            TraceLogPacks::LatestEvents => &[
                ("matrix_sdk::latest_events", LogLevel::Trace),
                ("matrix_sdk::send_queue", LogLevel::Trace),
                ("matrix_sdk::event_cache", LogLevel::Trace),
            ],
        }
    }
}

#[derive(Clone)]
pub struct TracingConfiguration {
    pub log_level: LogLevel,
    pub trace_log_packs: Vec<TraceLogPacks>,
    pub extra_targets: Vec<String>,
}

impl Default for TracingConfiguration {
    fn default() -> Self {
        Self {
            log_level: LogLevel::Info,
            trace_log_packs: Vec::new(),
            extra_targets: vec![
                "sages".to_owned(),
                "sages-call".to_owned(),
                "matrix_rtc_call_sdk".to_owned(),
                "rlobkit_app_events".to_owned(),
                "rlobkit_dialogs".to_owned(),
            ],
        }
    }
}

fn build_tracing_filter(config: &TracingConfiguration) -> String {
    let mut filters = vec!["panic=error".to_owned()];
    for (target, pack_level) in config
        .trace_log_packs
        .iter()
        .flat_map(|pack| pack.targets().iter().copied())
    {
        filters.push(format!("{target}={}", pack_level.as_str()));
    }
    filters.push(format!("sages-core={}", config.log_level.as_str()));
    filters.push(format!("matrix_sdk={}", config.log_level.as_str()));
    filters.push(format!("matrix_sdk_crypto={}", config.log_level.as_str()));
    for target in &config.extra_targets {
        filters.push(format!("{target}={}", config.log_level.as_str()));
    }
    filters.join(",")
}

#[cfg(not(target_family = "wasm"))]
fn init_logging_once(config: &TracingConfiguration) {
    let filter_string = build_tracing_filter(config);

    let first_install = TRACING_INIT.get().is_none();
    let filter_string = if first_install {
        std::env::var("RUST_LOG").unwrap_or(filter_string)
    } else {
        filter_string
    };

    TRACING_INIT.get_or_init(|| {
        log_panics::init();
        let _ = tracing_log::LogTracer::init();

        let filter = EnvFilter::try_new(&filter_string)
            .unwrap_or_else(|_| "sages-core=info".parse().unwrap());
        #[cfg(target_os = "android")]
        {
            use tracing_subscriber::layer::SubscriberExt as _;
            use tracing_subscriber::reload;
            let (filter_layer, handle) = reload::Layer::new(filter);
            let _ = FILTER_HANDLE.set(handle);
            let android_layer = paranoid_android::layer(env!("CARGO_PKG_NAME"));
            let subscriber = tracing_subscriber::registry()
                .with(filter_layer)
                .with(android_layer);
            let _ = tracing::subscriber::set_global_default(subscriber);
        }

        #[cfg(not(target_os = "android"))]
        {
            use tracing_subscriber::layer::SubscriberExt as _;
            use tracing_subscriber::reload;
            let (filter_layer, handle) = reload::Layer::new(filter);
            let _ = FILTER_HANDLE.set(handle);
            let subscriber = tracing_subscriber::registry()
                .with(filter_layer)
                .with(fmt::layer().with_target(true).without_time());
            let _ = tracing::subscriber::set_global_default(subscriber);
        }
    });

    if let Some(handle) = FILTER_HANDLE.get() {
        let filter = EnvFilter::try_new(&filter_string)
            .unwrap_or_else(|_| "sages-core=info".parse().unwrap());
        let _ = handle.reload(filter);
    }
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| info!(filter = filter_string.as_str(), "logging initialised"));
}

pub fn init_tracing() {
    init_logging(TracingConfiguration::default());
}

#[cfg(not(target_family = "wasm"))]
pub fn init_logging(config: TracingConfiguration) {
    init_logging_once(&config);
}

#[cfg(target_family = "wasm")]
pub fn init_logging(config: TracingConfiguration) {
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::reload;

    let filter_string = build_tracing_filter(&config);
    TRACING_INIT.get_or_init(|| {
        let filter = EnvFilter::try_new(&filter_string)
            .unwrap_or_else(|_| "sages-core=info".parse().unwrap());
        let (filter_layer, handle) = reload::Layer::new(filter);
        let _ = FILTER_HANDLE.set(handle);
        // The wasm layer alone has no filter: without this every TRACE from
        // the SDK reaches the browser console.
        let subscriber =
            tracing_subscriber::registry()
                .with(filter_layer)
                .with(tracing_wasm::WASMLayer::new(
                    tracing_wasm::WASMLayerConfig::default(),
                ));
        let _ = tracing::subscriber::set_global_default(subscriber);
    });

    if let Some(handle) = FILTER_HANDLE.get() {
        let filter = EnvFilter::try_new(&filter_string)
            .unwrap_or_else(|_| "sages-core=info".parse().unwrap());
        let _ = handle.reload(filter);
    }
}

pub fn reset_store_dir(path: &Path) {
    #[cfg(not(target_family = "wasm"))]
    {
        info!("resetting store dir {:?}", path);
        let _ = std::fs::remove_dir_all(path);
        let _ = std::fs::create_dir_all(path);
    }

    #[cfg(target_family = "wasm")]
    {
        let _ = path;
    }
}

pub fn trash_store_dir(path: &Path) {
    #[cfg(not(target_family = "wasm"))]
    {
        let trash_name = format!(
            "{}.trash.{}",
            path.file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default(),
            uuid::Uuid::new_v4()
        );
        if let Some(parent) = path.parent() {
            let trash = parent.join(&trash_name);
            match std::fs::rename(path, &trash) {
                Ok(()) => {
                    info!(
                        "Moved store dir {:?} -> {:?} for deferred cleanup",
                        path, trash
                    );
                }
                Err(e) => {
                    warn!("Failed to rename store dir {:?} to {:?}: {e}", path, trash);
                }
            }
        }
    }

    #[cfg(target_family = "wasm")]
    {
        let _ = path;
    }
}

pub(crate) async fn load_session(store_dir: &Path) -> Option<SessionInfo> {
    #[cfg(not(target_family = "wasm"))]
    {
        let new_path = session_file(store_dir);

        if let Ok(txt) = tokio::fs::read_to_string(&new_path).await {
            match serde_json::from_str::<SessionInfo>(&txt) {
                Ok(info) => return Some(info),
                Err(e) => {
                    warn!("Failed to parse session file at {:?}: {e}", new_path);
                }
            }
        }

        let bak_path = session_bak_file(store_dir);
        if let Ok(txt) = tokio::fs::read_to_string(&bak_path).await
            && let Ok(info) = serde_json::from_str::<SessionInfo>(&txt)
        {
            warn!("session file corrupt; recovered from backup");
            return Some(info);
        }

        let old_path = store_dir.join("session.json");
        if let Ok(txt) = tokio::fs::read_to_string(&old_path).await {
            match serde_json::from_str::<SessionInfo>(&txt) {
                Ok(info) => {
                    if let Some(parent) = new_path.parent() {
                        let _ = tokio::fs::create_dir_all(parent).await;
                    }

                    match tokio::fs::rename(&old_path, &new_path).await {
                        Ok(()) => {
                            info!(
                                "Migrated session file from {:?} to {:?}",
                                old_path, new_path
                            );
                        }
                        Err(rename_err) => {
                            warn!(
                                "rename({:?} -> {:?}) failed: {rename_err}; trying copy+delete",
                                old_path, new_path
                            );

                            match tokio::fs::write(&new_path, &txt).await {
                                Ok(()) => {
                                    let _ = tokio::fs::remove_file(&old_path).await;
                                    info!(
                                        "Migrated session file from {:?} to {:?} using copy+delete",
                                        old_path, new_path
                                    );
                                }
                                Err(write_err) => {
                                    warn!(
                                        "Failed to migrate session file to {:?}: {write_err}; leaving old file in place",
                                        new_path
                                    );
                                }
                            }
                        }
                    }

                    return Some(info);
                }
                Err(e) => {
                    warn!("Failed to parse legacy session file at {:?}: {e}", old_path);
                }
            }
        }

        None
    }

    #[cfg(target_family = "wasm")]
    {
        load_session_sync(store_dir)
    }
}

/// Keep a directory (and everything created under it) private to the user.
pub(crate) fn restrict_to_owner(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub fn remove_session_file(store_dir: &Path) {
    let _ = FsStorage.remove_file(&session_file(store_dir));
    let _ = FsStorage.remove_file(&session_bak_file(store_dir));
    let _ = FsStorage.remove_file(&store_dir.join("session.json"));
}

pub(crate) async fn load_room_list_cache(store_dir: &Path) -> Vec<RoomListEntry> {
    #[cfg(not(target_family = "wasm"))]
    {
        let path = room_list_cache_file(store_dir);
        match tokio::fs::read_to_string(path).await {
            Ok(txt) => serde_json::from_str::<Vec<RoomListEntry>>(&txt).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    #[cfg(target_family = "wasm")]
    {
        match FsStorage.read(&room_list_cache_file(store_dir)) {
            Ok(Some(bytes)) => {
                serde_json::from_slice::<Vec<RoomListEntry>>(&bytes).unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }
}

pub(crate) async fn write_room_list_cache(
    store_dir: &Path,
    entries: &[RoomListEntry],
) -> std::io::Result<()> {
    #[cfg(not(target_family = "wasm"))]
    {
        let payload = serde_json::to_string(entries).unwrap_or_default();
        tokio::fs::write(room_list_cache_file(store_dir), payload).await
    }

    #[cfg(target_family = "wasm")]
    {
        let payload = serde_json::to_string(entries).unwrap_or_default();
        FsStorage.write(&room_list_cache_file(store_dir), payload.as_bytes())
    }
}

pub struct SearchIndexConfig {
    pub(crate) dir: PathBuf,
    pub(crate) key: String,
}

pub fn search_index_config(store_dir: &Path) -> Option<SearchIndexConfig> {
    #[cfg(not(target_family = "wasm"))]
    {
        let dir = store_dir.join("search_index");
        let _ = std::fs::create_dir_all(&dir);

        let key_file = store_dir.join("search_index_key.txt");
        let key = match std::fs::read_to_string(&key_file) {
            Ok(existing) => {
                let trimmed = existing.trim().to_string();
                if trimmed.is_empty() {
                    let generated = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
                    let _ = std::fs::write(&key_file, &generated);
                    generated
                } else {
                    trimmed
                }
            }
            Err(_) => {
                let generated = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
                let _ = std::fs::write(&key_file, &generated);
                generated
            }
        };

        Some(SearchIndexConfig { dir, key })
    }

    #[cfg(target_family = "wasm")]
    {
        let _ = store_dir;
        None
    }
}

fn session_file(store_dir: &Path) -> PathBuf {
    let mut name = store_dir
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "session".into());

    name.push(".session.json");

    store_dir
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(name)
}

/// Restores (session file already should be available /
/// present, holding the resolved base URL) return `true` ->
/// `homeserver_url` with zero network at build (matrix-rust-sdk#3699).
/// Summary of a stored session for the app to decide whether to restore.
/// The access token is deliberately not exposed.
pub struct StoredSession {
    pub homeserver: String,
    pub user_id: String,
}

/// Read the stored session summary (sibling `<dir-name>.session.json`).
pub fn read_stored_session(base_store_dir: &Path) -> Option<StoredSession> {
    let info = load_session_sync(base_store_dir)?;
    Some(StoredSession {
        homeserver: info.homeserver,
        user_id: info.user_id,
    })
}

pub fn has_session_file(store_dir: &Path) -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        if std::fs::metadata(session_file(store_dir)).is_ok() {
            return true;
        }
        std::fs::metadata(store_dir.join("session.json")).is_ok()
    }

    #[cfg(target_family = "wasm")]
    {
        FsStorage.exists(&session_file(store_dir))
            || FsStorage.exists(&store_dir.join("session.json"))
    }
}

/// Best-effort cleanup of stale `probe_*` store dirs written by older versions
/// (each probe used to build a real SQLite store before it had to be thrown
/// away). Only runs inside an `accounts/` dir, keeps the caller's own dir, and
/// only removes directories. Real accounts and `<id>.session.json` siblings are
/// never touched. Probes no longer create any of this, so the sweep only ever
/// has to catch leftovers.
pub fn sweep_probe_dirs(store_dir: &Path) {
    #[cfg(not(target_family = "wasm"))]
    {
        let Some(accounts) = store_dir
            .parent()
            .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("accounts"))
        else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(accounts) else {
            return;
        };
        let keep = store_dir.file_name();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("probe_") || path.file_name() == keep {
                continue;
            }
            let idle = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d.as_secs() > 600);
            if !idle {
                continue;
            }
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }

    #[cfg(target_family = "wasm")]
    {
        let _ = store_dir;
    }
}

fn room_list_cache_file(store_dir: &Path) -> PathBuf {
    store_dir.join("room_list_cache.json")
}

fn session_bak_file(store_dir: &Path) -> PathBuf {
    let mut s = session_file(store_dir).as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

pub(crate) fn persist_session_sync(store_dir: &Path, info: &SessionInfo) -> std::io::Result<()> {
    let storage = FsStorage;
    let path = session_file(store_dir);
    if let Some(parent) = path.parent() {
        storage.create_dir_all(parent)?;
    }
    if storage.exists(&path) {
        // Never overwrite a good backup with a corrupt file.
        let valid = storage
            .read(&path)
            .ok()
            .flatten()
            .is_some_and(|bytes| serde_json::from_slice::<SessionInfo>(&bytes).is_ok());
        if valid {
            let _ = storage.copy(&path, &session_bak_file(store_dir));
        }
    }
    let payload = serde_json::to_string(info).unwrap();
    let tmp_path = path.with_extension("tmp");
    storage.write(&tmp_path, payload.as_bytes())?;
    // The payload holds the access token: keep it owner-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
    }
    storage.rename(&tmp_path, &path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let _ = std::fs::set_permissions(
            session_bak_file(store_dir),
            std::fs::Permissions::from_mode(0o600),
        );
    }
    Ok(())
}

pub(crate) async fn persist_session(store_dir: &Path, info: &SessionInfo) -> std::io::Result<()> {
    persist_session_sync(store_dir, info)
}

pub(crate) fn has_current_session_file(store_dir: &Path) -> bool {
    let storage = FsStorage;
    matches!(storage.read(&session_file(store_dir)), Ok(Some(_)))
        || matches!(storage.read(&session_bak_file(store_dir)), Ok(Some(_)))
}

pub(crate) fn load_session_sync(store_dir: &Path) -> Option<SessionInfo> {
    let storage = FsStorage;
    if let Ok(Some(bytes)) = storage.read(&session_file(store_dir))
        && let Ok(info) = serde_json::from_slice::<SessionInfo>(&bytes)
    {
        return Some(info);
    }
    if let Ok(Some(bytes)) = storage.read(&session_bak_file(store_dir))
        && let Ok(info) = serde_json::from_slice::<SessionInfo>(&bytes)
    {
        warn!("session file corrupt; recovered from backup");
        return Some(info);
    }
    let legacy = store_dir.join("session.json");
    if let Ok(Some(bytes)) = storage.read(&legacy)
        && let Ok(info) = serde_json::from_slice::<SessionInfo>(&bytes)
    {
        let new_path = session_file(store_dir);
        if let Some(parent) = new_path.parent() {
            let _ = storage.create_dir_all(parent);
        }
        if storage.rename(&legacy, &new_path).is_err() {
            let _ = storage.write(&new_path, &bytes);
        }
        return Some(info);
    }
    None
}

pub(crate) fn session_info_from_client(sdk: &matrix_sdk::Client) -> Option<SessionInfo> {
    let homeserver = sdk.homeserver().to_string();
    if let Some(full) = sdk.oauth().full_session() {
        return Some(SessionInfo {
            user_id: full.user.meta.user_id.to_string(),
            device_id: full.user.meta.device_id.to_string(),
            access_token: full.user.tokens.access_token.clone(),
            refresh_token: full.user.tokens.refresh_token.clone(),
            homeserver,
            auth_api: "oauth".to_string(),
            client_id: Some(full.client_id.to_string()),
            is_token_valid: true,
        });
    }
    let matrix_sess = sdk.matrix_auth().session()?;
    Some(SessionInfo {
        user_id: matrix_sess.meta.user_id.to_string(),
        device_id: matrix_sess.meta.device_id.to_string(),
        access_token: matrix_sess.tokens.access_token.clone(),
        refresh_token: matrix_sess.tokens.refresh_token.clone(),
        homeserver,
        auth_api: "matrix".to_string(),
        client_id: None,
        is_token_valid: true,
    })
}

pub(crate) async fn build_and_persist_session(sdk: &matrix_sdk::Client, store_dir: &Path) {
    let Some(info) = session_info_from_client(sdk) else {
        warn!("No restorable session available; not updating session file");
        return;
    };
    if let Err(e) = persist_session_sync(store_dir, &info) {
        warn!("failed to persist session: {e}");
    }
}
