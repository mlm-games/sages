use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
use repose_core::prelude::*;
use repose_core::signal::signal;

use mages_core::driver::{RoomListUpdate, TimelineUpdate, run_room_list, run_timeline};
use mages_core::qr_login::{QrLoginEvent, QrLoginSession, QrMatrix};
use mages_core::{HomeserverLoginDetails, MessageEvent, RoomListEntry};
use mages_core::{CoreClient, TimelineDiffKind};
use repose_core::{ImageHandle, RenderContext};

use crate::accounts::{self, StoredAccount};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Connect,
    Rooms,
    Timeline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PasswordLoginKind {
    Username,
    Email,
    Phone,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QrPhase {
    Idle,
    Starting,
    Ready,
    Scanned,
    WaitingForToken,
    SyncingSecrets,
}

pub enum Command {
    ProbeHomeserver { homeserver: String, generation: u64 },
    LoginPassword {
        homeserver: String,
        kind: PasswordLoginKind,
        identifier: String,
        country: String,
        password: String,
    },
    LoginSso { homeserver: String },
    LoginOauth { homeserver: String },
    StartQrLogin { homeserver: String },
    CancelQrLogin,
    SubmitQrCheckCode { code: u8 },
    OpenRoom { room_id: String },
    SendMessage { room_id: String, body: String },
    LoadImage { key: String, mxc: String, max_px: u32 },
    Logout,
}

pub enum Event {
    Connected { user_id: String, restored: bool },
    LoginFailed(String),
    HomeserverDetails(HomeserverLoginDetails),
    HomeserverProbeFailed(String),
    RoomsReset(Vec<RoomListEntry>),
    RoomListFailed(String),
    TimelineDiff { room_id: String, diff: TimelineDiffKind },
    TimelineFailed(String),
    LoggedOut,
    ImageLoaded { key: String, bytes: Vec<u8> },
    ImageFailed { key: String },
    QrReady(QrMatrix),
    QrScanned,
    QrWaitingForToken { user_code: String },
    QrSyncingSecrets,
    QrFailed(String),
}

pub struct Store {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
    pub screen: Signal<Screen>,
    pub homeserver: Signal<String>,
    pub username: Signal<String>,
    pub password: Signal<String>,
    pub busy: Signal<bool>,
    pub status: Signal<Option<String>>,
    pub homeserver_details: Signal<Option<HomeserverLoginDetails>>,
    pub checking_server: Signal<bool>,
    pub password_login_kind: Signal<PasswordLoginKind>,
    pub phone_country: Signal<String>,
    pub show_password_login: Signal<bool>,
    pub sso_in_progress: Signal<bool>,
    pub oauth_in_progress: Signal<bool>,
    pub qr_phase: Signal<QrPhase>,
    pub qr_matrix: Signal<Option<QrMatrix>>,
    pub qr_user_code: Signal<Option<String>>,
    pub qr_check_code: Signal<String>,
    pub adding_account: Signal<bool>,
    pub accounts: Signal<Vec<StoredAccount>>,
    pub active_account: Signal<Option<String>>,
    pub rooms: Signal<Vec<RoomListEntry>>,
    pub messages: Signal<Vec<MessageEvent>>,
    pub active_room: Signal<Option<String>>,
    pub active_room_name: Signal<String>,
    pub message_text: Signal<String>,
    pub data_dir: PathBuf,
    render_cx: std::cell::OnceCell<RenderContext>,
    images: Signal<std::collections::HashMap<String, ImageHandle>>,
    image_pending: std::cell::RefCell<std::collections::HashSet<String>>,
    image_failed: std::cell::RefCell<std::collections::HashSet<String>>,
    probe_generation: Arc<AtomicU64>,
}

pub fn base_store_dir() -> PathBuf {
    dirs::data_dir()
        .map(|d| d.join("mages-re"))
        .unwrap_or_else(|| PathBuf::from(".mages-re"))
}

impl Store {
    pub fn new() -> Rc<Self> {
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
        let (evt_tx, evt_rx) = crossbeam_channel::unbounded();
        let data_dir = base_store_dir();
        let probe_generation = Arc::new(AtomicU64::new(0));
        spawn_background(cmd_rx, evt_tx.clone(), probe_generation.clone());
        let accounts_file = accounts::load_accounts(&data_dir);
        Rc::new(Self {
            commands: cmd_tx,
            events: evt_rx,
            screen: signal(Screen::Connect),
            homeserver: signal(restore_default_homeserver(&accounts_file)),
            username: signal(String::new()),
            password: signal(String::new()),
            busy: signal(false),
            status: signal(None),
            homeserver_details: signal(None),
            checking_server: signal(false),
            password_login_kind: signal(PasswordLoginKind::Username),
            phone_country: signal(String::new()),
            show_password_login: signal(false),
            sso_in_progress: signal(false),
            oauth_in_progress: signal(false),
            qr_phase: signal(QrPhase::Idle),
            qr_matrix: signal(None),
            qr_user_code: signal(None),
            qr_check_code: signal(String::new()),
            adding_account: signal(false),
            accounts: signal(accounts_file.accounts),
            active_account: signal(accounts_file.active_id),
            rooms: signal(Vec::new()),
            messages: signal(Vec::new()),
            active_room: signal(None),
            active_room_name: signal(String::new()),
            message_text: signal(String::new()),
            data_dir,
            render_cx: std::cell::OnceCell::new(),
            images: signal(std::collections::HashMap::new()),
            image_pending: std::cell::RefCell::new(std::collections::HashSet::new()),
            image_failed: std::cell::RefCell::new(std::collections::HashSet::new()),
            probe_generation,
        })
    }

    pub fn set_render_cx(&self, cx: RenderContext) {
        let _ = self.render_cx.set(cx);
    }

    pub fn image_handle(&self, key: &str) -> Option<ImageHandle> {
        self.images.get().get(key).copied()
    }

    pub fn image_loading(&self, key: &str) -> bool {
        self.image_pending.borrow().contains(key)
    }

    fn image_key(mxc: &str, max_px: u32) -> String {
        format!("{mxc}@{max_px}")
    }

    /// Kick off an mxc thumbnail download unless it is cached or in flight.
    pub fn request_image(&self, mxc: &str, max_px: u32) {
        let key = Self::image_key(mxc, max_px);
        if self.images.get().contains_key(&key)
            || self.image_pending.borrow().contains(&key)
            || self.image_failed.borrow().contains(&key)
        {
            return;
        }
        self.image_pending.borrow_mut().insert(key.clone());
        let _ = self.commands.send(Command::LoadImage {
            key,
            mxc: mxc.to_string(),
            max_px,
        });
    }

    pub fn finish_image(&self, key: String) {
        self.image_pending.borrow_mut().remove(&key);
        self.image_failed.borrow_mut().insert(key);
    }

    pub fn image_loaded(&self, key: String, handle: ImageHandle) {
        self.image_pending.borrow_mut().remove(&key);
        let mut map = self.images.get();
        map.insert(key, handle);
        self.images.set(map);
    }

    pub fn reload_accounts(&self) {
        let file = accounts::load_accounts(&self.data_dir);
        self.accounts.set(file.accounts);
        self.active_account.set(file.active_id);
    }

    pub fn begin_probe(&self) {
        let generation = self.probe_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let homeserver = self.homeserver.get().trim().to_string();
        if homeserver.is_empty() {
            self.homeserver_details.set(None);
            self.checking_server.set(false);
            return;
        }
        self.checking_server.set(true);
        let _ = self.commands.send(Command::ProbeHomeserver {
            homeserver,
            generation,
        });
    }

    pub fn open_room(&self, room_id: &str) {
        let name = self
            .rooms
            .get()
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| room_id.to_string());
        self.active_room_name.set(name);
        self.messages.set(Vec::new());
        self.active_room.set(Some(room_id.to_string()));
        self.screen.set(Screen::Timeline);
        let _ = self.commands.send(Command::OpenRoom {
            room_id: room_id.to_string(),
        });
    }
}

fn restore_default_homeserver(accounts_file: &accounts::AccountsFile) -> String {
    accounts_file
        .active_id
        .as_deref()
        .and_then(|id| accounts_file.accounts.iter().find(|a| a.id == id))
        .map(|a| a.homeserver.clone())
        .unwrap_or_else(|| "https://matrix.org".to_string())
}

fn spawn_background(rx: Receiver<Command>, tx: Sender<Event>, probe_generation: Arc<AtomicU64>) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send(Event::LoginFailed(format!(
                    "failed to start runtime: {e}"
                )));
                return;
            }
        };
        rt.block_on(background(rx, tx, probe_generation));
    });
}

fn start_forwarder<T>(
    rx: Receiver<T>,
    map: impl Fn(T) -> Event + Send + 'static,
    tx: Sender<Event>,
) where
    T: Send + 'static,
{
    std::thread::spawn(move || {
        while let Ok(item) = rx.recv() {
            if tx.send(map(item)).is_err() {
                break;
            }
        }
    });
}

fn start_room_list(core: &Arc<CoreClient>, store_dir: PathBuf, tx: &Sender<Event>) {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<RoomListUpdate>();
    let core2 = core.clone();
    tokio::spawn(async move {
        run_room_list(core2, store_dir, upd_tx).await;
    });
    start_forwarder(
        upd_rx,
        |upd| match upd {
            RoomListUpdate::Reset(items) => Event::RoomsReset(items),
            RoomListUpdate::Error(msg) => Event::RoomListFailed(msg),
        },
        tx.clone(),
    );
}

fn start_timeline(core: &Arc<CoreClient>, room_id: String, tx: &Sender<Event>) {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<TimelineUpdate>();
    let core2 = core.clone();
    tokio::spawn(async move {
        run_timeline(core2, room_id, upd_tx).await;
    });
    start_forwarder(
        upd_rx,
        |upd| match upd {
            TimelineUpdate::Diff(room_id, diff) => Event::TimelineDiff { room_id, diff },
            TimelineUpdate::Error(msg) => Event::TimelineFailed(msg),
        },
        tx.clone(),
    );
}

async fn open_core(
    homeserver: &str,
    base: &Path,
    account_id: Option<&str>,
) -> Result<(Arc<CoreClient>, PathBuf), String> {
    let base_str = base.to_string_lossy();
    mages_core::open_account(homeserver, base_str.as_ref(), account_id, None, None)
        .await
        .map(|open| (open.core, open.store_dir))
        .map_err(|e| format!("{e}"))
}

fn finish_login_account(
    base: &Path,
    account_id: &str,
    core: &Arc<CoreClient>,
    store_dir: &Path,
    tx: &Sender<Event>,
) -> String {
    let user_id = core.sdk.user_id().map(|u| u.to_string()).unwrap_or_default();
    let resolved_hs = core.sdk.homeserver().to_string();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let mut file = accounts::load_accounts(base);
    file.accounts.retain(|a| a.user_id != user_id);
    file.accounts.push(StoredAccount {
        id: account_id.to_string(),
        user_id: user_id.clone(),
        homeserver: resolved_hs,
        added_at_ms: now_ms,
    });
    file.active_id = Some(account_id.to_string());
    accounts::save_accounts(base, &file);

    mages_core::spawn_session_supervision(core.clone(), store_dir.to_path_buf());
    start_room_list(core, store_dir.to_path_buf(), tx);
    let _ = tx.send(Event::Connected {
        user_id: user_id.clone(),
        restored: false,
    });
    user_id
}

async fn restore_active(base: &Path, tx: &Sender<Event>) -> Option<(String, Arc<CoreClient>)> {
    accounts::migrate_legacy(base);
    let file = accounts::load_accounts(base);
    let active = file
        .active_id
        .clone()
        .or_else(|| file.accounts.first().map(|a| a.id.clone()))?;
    let store_dir = accounts::account_store_dir(base, &active);
    if !mages_core::has_session_file(&store_dir) && !store_dir.join("session.json").exists() {
        log::warn!("no session file for account {}", active);
        return None;
    }
    let stored = mages_core::read_stored_session(&store_dir)?;
    match open_core(&stored.homeserver, base, Some(&active)).await {
        Ok((core, store_dir)) => {
            match mages_core::restore_session(&core, &store_dir).await {
                mages_core::RestoreOutcome::Restored { user_id } => {
                    mages_core::spawn_session_supervision(core.clone(), store_dir.clone());
                    start_room_list(&core, store_dir, tx);
                    let _ = tx.send(Event::Connected {
                        user_id,
                        restored: true,
                    });
                    Some((active, core))
                }
                mages_core::RestoreOutcome::NoSession => None,
                mages_core::RestoreOutcome::Invalidated { message } => {
                    let mut file = accounts::load_accounts(base);
                    file.accounts.retain(|a| a.id != active);
                    if file.active_id.as_deref() == Some(active.as_str()) {
                        file.active_id = file.accounts.first().map(|a| a.id.clone());
                    }
                    accounts::save_accounts(base, &file);
                    let _ = tx.send(Event::LoginFailed(message));
                    None
                }
            }
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("session restore failed: {e}")));
            None
        }
    }
}

async fn login_password(
    homeserver: String,
    kind: PasswordLoginKind,
    identifier: String,
    country: String,
    password: String,
    base: &Path,
    tx: &Sender<Event>,
) -> Option<(String, Arc<CoreClient>)> {
    let account_id = accounts::new_account_id();
    let (core, store_dir) = match open_core(&homeserver, base, Some(&account_id)).await {
        Ok(pair) => pair,
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("could not connect: {e}")));
            return None;
        }
    };

    let core_kind = match kind {
        PasswordLoginKind::Username => mages_core::PasswordLoginKind::Username,
        PasswordLoginKind::Email => mages_core::PasswordLoginKind::Email,
        PasswordLoginKind::Phone => mages_core::PasswordLoginKind::Phone,
    };
    let result = mages_core::password_login(
        &core,
        core_kind,
        identifier.trim(),
        Some(country.trim()),
        &password,
    )
    .await;

    match result {
        Ok(()) => {
            mages_core::post_login_setup(&core, &store_dir).await;
            finish_login_account(base, &account_id, &core, &store_dir, tx);
            Some((account_id, core))
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("login failed: {e}")));
            None
        }
    }
}

async fn login_sso(
    homeserver: String,
    base: &Path,
    tx: &Sender<Event>,
) -> Option<(String, Arc<CoreClient>)> {
    let account_id = accounts::new_account_id();
    let (core, store_dir) = match open_core(&homeserver, base, Some(&account_id)).await {
        Ok(pair) => pair,
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("could not connect: {e}")));
            return None;
        }
    };
    match mages_core::login_sso_loopback(&core, |url| {
        if let Err(e) = open::that_detached(&url) {
            log::error!("failed to open browser: {e}");
        }
    })
    .await
    {
        Ok(()) => {
            mages_core::post_login_setup(&core, &store_dir).await;
            finish_login_account(base, &account_id, &core, &store_dir, tx);
            Some((account_id, core))
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("SSO sign-in failed: {e}")));
            None
        }
    }
}

async fn login_oauth(
    homeserver: String,
    base: &Path,
    tx: &Sender<Event>,
) -> Option<(String, Arc<CoreClient>)> {
    let account_id = accounts::new_account_id();
    let (core, store_dir) = match open_core(&homeserver, base, Some(&account_id)).await {
        Ok(pair) => pair,
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("could not connect: {e}")));
            return None;
        }
    };
    match mages_core::login_oauth_loopback(&core, Some("Mages".to_string()), |url| {
        if let Err(e) = open::that_detached(&url) {
            log::error!("failed to open browser: {e}");
        }
    })
    .await
    {
        Ok(()) => {
            mages_core::post_login_setup(&core, &store_dir).await;
            finish_login_account(base, &account_id, &core, &store_dir, tx);
            Some((account_id, core))
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("OAuth sign-in failed: {e}")));
            None
        }
    }
}

async fn background(rx: Receiver<Command>, tx: Sender<Event>, probe_generation: Arc<AtomicU64>) {
    let base = base_store_dir();
    let mut session: Option<(String, Arc<CoreClient>)> = restore_active(&base, &tx).await;
    let mut qr_session: Option<(String, QrLoginSession)> = None;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Command::ProbeHomeserver {
                homeserver,
                generation,
            } => {
                let tx2 = tx.clone();
                let base2 = base.clone();
                let probe_generation2 = probe_generation.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    if probe_generation2.load(Ordering::SeqCst) != generation {
                        return;
                    }
                    match mages_core::probe_homeserver(
                        &homeserver,
                        base2.to_string_lossy().as_ref(),
                        None,
                    )
                    .await
                    {
                        Ok(details) => {
                            let _ = tx2.send(Event::HomeserverDetails(details));
                        }
                        Err(e) => {
                            let _ = tx2.send(Event::HomeserverProbeFailed(format!("{e}")));
                        }
                    }
                });
            }
            Command::LoginPassword {
                homeserver,
                kind,
                identifier,
                country,
                password,
            } => {
                if let Some((id, _)) = &session {
                    log::warn!("login while already signed in as {id}");
                }
                session = login_password(
                    homeserver, kind, identifier, country, password, &base, &tx,
                )
                .await;
            }
            Command::LoginSso { homeserver } => {
                session = login_sso(homeserver, &base, &tx).await;
            }
            Command::LoginOauth { homeserver } => {
                session = login_oauth(homeserver, &base, &tx).await;
            }
            Command::StartQrLogin { homeserver } => {
                let account_id = accounts::new_account_id();
                match open_core(&homeserver, &base, Some(&account_id)).await {
                    Ok((core, store_dir)) => {
                        let (qr_tx, qr_rx) = crossbeam_channel::unbounded::<QrLoginEvent>();
                        match QrLoginSession::start(
                            core.clone(),
                            store_dir.clone(),
                            Some("Mages".to_string()),
                            qr_tx,
                        ) {
                            Ok(qr) => {
                                let tx2 = tx.clone();
                                let base2 = base.clone();
                                let core2 = core.clone();
                                let store_dir2 = store_dir.clone();
                                let account_id2 = account_id.clone();
                                tokio::task::spawn_blocking(move || {
                                    while let Ok(evt) = qr_rx.recv() {
                                        match evt {
                                            QrLoginEvent::Ready(matrix) => {
                                                let _ = tx2.send(Event::QrReady(matrix));
                                            }
                                            QrLoginEvent::Scanned => {
                                                let _ = tx2.send(Event::QrScanned);
                                            }
                                            QrLoginEvent::WaitingForToken { user_code } => {
                                                let _ = tx2.send(Event::QrWaitingForToken {
                                                    user_code,
                                                });
                                            }
                                            QrLoginEvent::SyncingSecrets => {
                                                let _ = tx2.send(Event::QrSyncingSecrets);
                                            }
                                            QrLoginEvent::Done => {
                                                finish_login_account(
                                                    &base2,
                                                    &account_id2,
                                                    &core2,
                                                    &store_dir2,
                                                    &tx2,
                                                );
                                            }
                                            QrLoginEvent::Error { message } => {
                                                let _ = tx2.send(Event::QrFailed(message));
                                            }
                                        }
                                    }
                                });
                                qr_session = Some((account_id, qr));
                            }
                            Err(e) => {
                                let _ = remove_account_data(&base, &account_id);
                                let _ = tx.send(Event::QrFailed(format!(
                                    "failed to start QR login: {e}"
                                )));
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Event::QrFailed(format!("could not connect: {e}")));
                    }
                }
            }
            Command::CancelQrLogin => {
                if let Some((account_id, qr)) = qr_session.take() {
                    if qr.cancel().await {
                        let _ = remove_account_data(&base, &account_id);
                    }
                }
            }
            Command::SubmitQrCheckCode { code } => {
                if let Some((_, qr)) = &qr_session {
                    if let Err(e) = qr.submit_check_code(code).await {
                        let _ = tx.send(Event::QrFailed(format!("{e}")));
                    }
                } else {
                    let _ = tx.send(Event::QrFailed(
                        "QR login is not waiting for a check code".to_string(),
                    ));
                }
            }
            Command::OpenRoom { room_id } => {
                if let Some((_, core)) = &session {
                    start_timeline(core, room_id, &tx);
                } else {
                    let _ = tx.send(Event::TimelineFailed(
                        "not signed in".to_string(),
                    ));
                }
            }
            Command::LoadImage { key, mxc, max_px } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        match core
                            .media_thumbnail_bytes(&mxc, max_px, max_px, false)
                            .await
                        {
                            Ok(bytes) => {
                                let _ = tx2.send(Event::ImageLoaded { key, bytes });
                            }
                            Err(e) => {
                                log::warn!("image load failed for {key}: {e}");
                                let _ = tx2.send(Event::ImageFailed { key });
                            }
                        }
                    });
                } else {
                    let _ = tx.send(Event::ImageFailed { key });
                }
            }
            Command::SendMessage { room_id, body } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.send_message(room_id, body, None).await {
                            log::error!("send failed: {e}");
                        }
                    });
                }
            }
            Command::Logout => {
                if let Some((account_id, _)) = session.take() {
                    let mut file = accounts::load_accounts(&base);
                    file.accounts.retain(|a| a.id != account_id);
                    if file.active_id.as_deref() == Some(account_id.as_str()) {
                        file.active_id = file.accounts.first().map(|a| a.id.clone());
                    }
                    accounts::save_accounts(&base, &file);
                    let store_dir = accounts::account_store_dir(&base, &account_id);
                    let parent = store_dir.parent().map(|p| p.to_path_buf());
                    let name = store_dir.file_name().and_then(|n| n.to_str()).map(|n| n.to_string());
                    if let (Some(parent), Some(name)) = (parent, name) {
                        let _ = std::fs::remove_file(parent.join(format!("{name}.session.json")));
                    }
                }
                session = None;
                let _ = tx.send(Event::LoggedOut);
            }
        }
    }
}

fn remove_account_data(base: &Path, account_id: &str) -> std::io::Result<()> {
    let store_dir = accounts::account_store_dir(base, account_id);
    if store_dir.exists() {
        std::fs::remove_dir_all(&store_dir)?;
    }
    let parent = store_dir.parent().map(|p| p.to_path_buf());
    let file_name = store_dir.file_name().and_then(|n| n.to_str()).map(|n| n.to_string());
    if let (Some(parent), Some(name)) = (parent, file_name) {
        let session = parent.join(format!("{name}.session.json"));
        if session.exists() {
            std::fs::remove_file(&session)?;
        }
    }
    Ok(())
}
