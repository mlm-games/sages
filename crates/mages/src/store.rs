use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use repose_core::prelude::*;
use repose_core::signal::signal;

use mages_core::driver::{RoomListUpdate, TimelineUpdate, run_room_list, run_timeline};
use mages_core::{MessageEvent, RoomListEntry};
use mages_core::{CoreClient, TimelineDiffKind};

#[derive(Clone, PartialEq, Eq)]
pub enum Screen {
    Connect,
    Rooms,
    Timeline,
}

pub enum Command {
    Login {
        homeserver: String,
        username: String,
        password: String,
    },
    LoginSso {
        homeserver: String,
    },
    OpenRoom {
        room_id: String,
    },
    SendMessage {
        room_id: String,
        body: String,
    },
    Logout,
}

pub enum Event {
    Connected { user_id: String, restored: bool },
    LoginFailed(String),
    RoomsReset(Vec<RoomListEntry>),
    RoomListFailed(String),
    TimelineDiff { room_id: String, diff: TimelineDiffKind },
    TimelineFailed(String),
    LoggedOut,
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
    pub rooms: Signal<Vec<RoomListEntry>>,
    pub messages: Signal<Vec<MessageEvent>>,
    pub active_room: Signal<Option<String>>,
    pub active_room_name: Signal<String>,
    pub message_text: Signal<String>,
    pub data_dir: PathBuf,
}

pub fn base_store_dir() -> PathBuf {
    dirs::data_dir()
        .map(|d| d.join("mages-re"))
        .unwrap_or_else(|| PathBuf::from(".mages-re"))
}

fn session_file_path(base: &Path) -> Option<PathBuf> {
    let name = format!("{}.session.json", base.file_name()?.to_str()?);
    Some(base.parent().unwrap_or(Path::new(".")).join(name))
}

impl Store {
    pub fn new() -> Rc<Self> {
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
        let (evt_tx, evt_rx) = crossbeam_channel::unbounded();
        let data_dir = base_store_dir();
        spawn_background(cmd_rx, evt_tx.clone());
        Rc::new(Self {
            commands: cmd_tx,
            events: evt_rx,
            screen: signal(Screen::Connect),
            homeserver: signal("https://matrix.org".to_string()),
            username: signal(String::new()),
            password: signal(String::new()),
            busy: signal(false),
            status: signal(None),
            rooms: signal(Vec::new()),
            messages: signal(Vec::new()),
            active_room: signal(None),
            active_room_name: signal(String::new()),
            message_text: signal(String::new()),
            data_dir,
        })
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

fn spawn_background(rx: Receiver<Command>, tx: Sender<Event>) {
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
        rt.block_on(background(rx, tx));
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

/// Open an account (restore or probe). Returns the shared client and the
/// store dir on success, or an error message for the UI.
async fn open_core(
    homeserver: &str,
    base: &Path,
) -> Result<(Arc<CoreClient>, PathBuf), String> {
    let base_str = base.to_string_lossy();
    mages_core::open_account(homeserver, base_str.as_ref(), None, None, None)
        .await
        .map(|open| (open.core, open.store_dir))
        .map_err(|e| format!("{e}"))
}

async fn restore_session(base: &Path, tx: &Sender<Event>) -> Option<Arc<CoreClient>> {
    let stored = mages_core::read_stored_session(base)?;
    match open_core(&stored.homeserver, base).await {
        Ok((core, store_dir)) => {
            mages_core::post_login_setup(&core, &store_dir).await;
            start_room_list(&core, store_dir, tx);
            Some(core)
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("session restore failed: {e}")));
            None
        }
    }
}

async fn login(
    homeserver: String,
    username: String,
    password: String,
    base: &Path,
    tx: &Sender<Event>,
) -> Option<Arc<CoreClient>> {
    let (core, store_dir) = match open_core(&homeserver, base).await {
        Ok(pair) => pair,
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("could not connect: {e}")));
            return None;
        }
    };
    match core.sdk.matrix_auth().login_username(&username, &password).send().await {
        Ok(_) => {
            mages_core::post_login_setup(&core, &store_dir).await;
            start_room_list(&core, store_dir, tx);
            let user_id = core
                .sdk
                .user_id()
                .map(|u| u.to_string())
                .unwrap_or_default();
            let _ = tx.send(Event::Connected {
                user_id,
                restored: false,
            });
            Some(core)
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
) -> Option<Arc<CoreClient>> {
    let (core, store_dir) = match open_core(&homeserver, base).await {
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
            start_room_list(&core, store_dir, tx);
            let user_id = core
                .sdk
                .user_id()
                .map(|u| u.to_string())
                .unwrap_or_default();
            let _ = tx.send(Event::Connected {
                user_id,
                restored: false,
            });
            Some(core)
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("SSO sign-in failed: {e}")));
            None
        }
    }
}

async fn background(rx: Receiver<Command>, tx: Sender<Event>) {
    let base = base_store_dir();
    let mut session: Option<Arc<CoreClient>> = None;

    if mages_core::has_session_file(&base) {
        session = restore_session(&base, &tx).await;
        if let Some(core) = &session {
            let user_id = core
                .sdk
                .user_id()
                .map(|u| u.to_string())
                .unwrap_or_default();
            let _ = tx.send(Event::Connected {
                user_id,
                restored: true,
            });
        }
    }

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Command::Login {
                homeserver,
                username,
                password,
            } => {
                session = login(homeserver, username, password, &base, &tx).await;
            }
            Command::LoginSso { homeserver } => {
                session = login_sso(homeserver, &base, &tx).await;
            }
            Command::OpenRoom { room_id } => {
                if let Some(core) = &session {
                    start_timeline(core, room_id, &tx);
                }
            }
            Command::SendMessage { room_id, body } => {
                if let Some(core) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.send_message(room_id, body, None).await {
                            log::error!("send failed: {e}");
                        }
                    });
                }
            }
            Command::Logout => {
                session = None;
                if let Some(path) = session_file_path(&base) {
                    let _ = std::fs::remove_file(path);
                }
                let _ = tx.send(Event::LoggedOut);
            }
        }
    }
}
