use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
use repose_core::prelude::*;
use repose_core::signal::signal;

use mages_core::driver::{RoomListUpdate, SyncStateUpdate, TimelineUpdate, TypingUpdate, run_room_list, run_sync_state, run_timeline, run_typing, SessionGuard};
use mages_core::{ConnectionState, RoomHeroInfo, SpaceParentInfo};
use mages_core::qr_login::{QrLoginEvent, QrLoginSession, QrMatrix};
use mages_core::{HomeserverLoginDetails, MessageEvent, RoomListEntry};
use mages_core::{CoreClient, TimelineDiffKind};
use mages_core::{AttachmentInfo, SeenByEntry};
use repose_core::{ImageHandle, RenderContext};

use crate::accounts::{self, StoredAccount};
use crate::settings::Settings;

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    Rooms,
    Room { room_id: String, name: String, event_id: Option<String> },
    Thread { room_id: String, root_event_id: String, room_name: String, focused_event_id: Option<String> },
    Security,
    Discover,
    Search,
    Spaces,
    SpaceDetail { space_id: String, name: String },
    SpaceSettings { space_id: String },
    RoomInfo { room_id: String },
    MediaGallery { room_id: String },
    NotificationRules,
    MediaCache,
    Bookmarks,
    Wallpaper,
    RoomWallpaper { room_id: String },
    MessageMenu,
    QuickReactions,
    ImagePackEditor { room_id: String },
    ForwardPicker { room_id: String, event_ids: Vec<String> },
}



#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AliasCheckState {
    Unknown,
    Checking,
    Available,
    Taken,
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoomTypeFilter {
    All,
    Favourites,
    Groups,
    Dms,
    Invites,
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
    MarkRead { room_id: String, send_public_receipt: bool },
    MarkUnread { room_id: String },
    SetRoomFavourite { room_id: String, value: bool },
    SetRoomLowPriority { room_id: String, value: bool },
    SetRoomMuted { room_id: String, muted: bool },
    AcceptInvite { room_id: String },
    DeclineInvite {
        room_id: String,
        block_user: bool,
        report_room: bool,
        reason: String,
    },
    LeaveRooms { room_ids: Vec<String> },
    FetchRoomInviter { room_id: String },
    FetchRoomMeta { room_ids: Vec<String> },
    RefreshSync,
    SwitchAccount { account_id: String },
    RemoveAccount { account_id: String },
    SessionReady {
        id: String,
        core: Arc<CoreClient>,
        guard: SessionGuard,
    },
    CheckRoomAlias { alias: String, generation: u64 },
    CreateRoom {
        name: Option<String>,
        topic: Option<String>,
        invitees: Vec<String>,
        is_public: bool,
        room_alias: Option<String>,
    },
    React {
        room_id: String,
        event_id: String,
        key: String,
    },
    RedactEvent {
        room_id: String,
        event_id: String,
    },
    EditMessage {
        room_id: String,
        event_id: String,
        body: String,
    },
    SendReply {
        room_id: String,
        body: String,
        formatted_body: Option<String>,
        reply_to_event_id: String,
    },
    SendMarkdownMessage {
        room_id: String,
        body: String,
        formatted_body: Option<String>,
    },
    SendThreadText {
        room_id: String,
        root_event_id: String,
        body: String,
    },
    PaginateBack {
        room_id: String,
    },
    SeenBy {
        room_id: String,
        event_id: String,
    },
    RetrySend {
        room_id: String,
        txn_id: String,
    },
    SetTyping {
        room_id: String,
        typing: bool,
    },
    ReportContent {
        room_id: String,
        event_id: String,
        reason: String,
    },
    PinEvent {
        room_id: String,
        event_id: String,
        pin: bool,
    },
    LoadPinned {
        room_id: String,
    },
    FetchEventDetails {
        room_id: String,
        event_id: String,
        key: String,
    },
    DownloadAttachment {
        key: String,
        attachment: AttachmentInfo,
        open_when_ready: bool,
    },
    PlayVoice {
        event_id: String,
        path: String,
    },
    StopVoice,
    VotePoll {
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    },
    EndPoll {
        room_id: String,
        event_id: String,
    },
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
    SyncStateChanged(ConnectionState),
    RoomActionFailed(String),
    ParentSpacesReady(std::collections::HashMap<String, Vec<SpaceParentInfo>>),
    RoomHeroesReady(std::collections::HashMap<String, Vec<RoomHeroInfo>>),
    InviterReady { room_id: String, name: Option<String> },
    InviteActionDone { success: bool, message: Option<String> },
    AliasCheckResult { generation: u64, state: AliasCheckState },
    RoomCreated { room_id: String },
    RoomCreateFailed(String),
    AccountsChanged,
    SeenByReady {
        event_id: String,
        entries: Vec<SeenByEntry>,
    },
    SeenByFailed {
        event_id: String,
    },
    TypingUsers {
        room_id: String,
        users: Vec<String>,
    },
    PinnedReady {
        room_id: String,
        ids: Vec<String>,
    },
    PinnedFailed(String),
    PinFailed(String),
    EventDetailsReady {
        key: String,
        event: Option<MessageEvent>,
    },
    AttachmentDownloaded {
        key: String,
        path: String,
        open_when_ready: bool,
    },
    AttachmentDownloadFailed {
        key: String,
    },
    VoiceTick {
        event_id: String,
        position_ms: u64,
    },
    VoiceEnded,
    MutationDone,
}

#[derive(Clone)]
pub struct ReadReceiptsUi {
    pub event_id: String,
    pub entries: Vec<SeenByEntry>,
}

#[derive(Clone)]
pub struct DeclineInviteUi {
    pub room_id: String,
    pub room_name: String,
    pub inviter_name: Option<String>,
    pub is_loading: bool,
}

pub struct Store {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
    pub nav: Signal<Vec<Route>>,
    pub settings: Signal<Settings>,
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
    pub rooms_loading: Signal<bool>,
    pub parent_spaces: Signal<std::collections::HashMap<String, Vec<SpaceParentInfo>>>,
    pub room_heroes: Signal<std::collections::HashMap<String, Vec<RoomHeroInfo>>>,
    meta_key: std::cell::RefCell<String>,
    pub room_search: Signal<String>,
    pub unread_only: Signal<bool>,
    pub type_filter: Signal<RoomTypeFilter>,
    pub selection_mode: Signal<bool>,
    pub selected_rooms: Signal<Vec<String>>,
    pub offline_banner: Signal<Option<ConnectionState>>,

    pub room_actions_sheet: Signal<Option<(String, String)>>,
    pub decline_invite: Signal<Option<DeclineInviteUi>>,
    pub show_leave_confirm: Signal<bool>,
    pub start_chat_open: Signal<bool>,
    pub account_switcher_open: Signal<bool>,
    pub create_room_open: Signal<bool>,
    pub alias_check: Signal<AliasCheckState>,
    pub create_room_error: Signal<Option<String>>,
    pub create_room_busy: Signal<bool>,
    alias_generation: Arc<AtomicU64>,
    pub messages: Signal<Vec<MessageEvent>>,
    pub active_room: Signal<Option<String>>,
    pub active_room_name: Signal<String>,
    pub message_text: Signal<String>,
    pub typing_users: Signal<Vec<String>>,
    pub reply_to: Signal<Option<MessageEvent>>,
    pub editing: Signal<Option<MessageEvent>>,
    pub message_actions: Signal<Option<MessageEvent>>,
    pub read_receipts: Signal<Option<ReadReceiptsUi>>,
    pub pinned_ids: Signal<Vec<String>>,
    pub pinned_open: Signal<bool>,
    pub pinned_details: Signal<std::collections::HashMap<String, Option<MessageEvent>>>,
    pub report_target: Signal<Option<MessageEvent>>,
    pub voice_playing: Signal<Option<String>>,
    pub voice_position: Signal<u64>,
    pub attachment_busy: Signal<Option<String>>,
    voice_pending: std::cell::RefCell<Option<String>>,
    seen_by_fetched: std::cell::RefCell<std::collections::HashSet<String>>,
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
        let settings = crate::settings_file::load_settings();
        let probe_generation = Arc::new(AtomicU64::new(0));
        spawn_background(cmd_rx, evt_tx.clone(), probe_generation.clone(), cmd_tx.clone());
        let accounts_file = accounts::load_accounts(&data_dir);
        Rc::new(Self {
            commands: cmd_tx,
            events: evt_rx,
            nav: signal(Vec::new()),
            settings: signal(settings),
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
            rooms_loading: signal(true),
            parent_spaces: signal(std::collections::HashMap::new()),
            room_heroes: signal(std::collections::HashMap::new()),
            meta_key: std::cell::RefCell::new(String::new()),
            room_search: signal(String::new()),
            unread_only: signal(false),
            type_filter: signal(RoomTypeFilter::All),
            selection_mode: signal(false),
            selected_rooms: signal(Vec::new()),
            offline_banner: signal(None),

            room_actions_sheet: signal(None),
            decline_invite: signal(None),
            show_leave_confirm: signal(false),
            start_chat_open: signal(false),
            account_switcher_open: signal(false),
            create_room_open: signal(false),
            alias_check: signal(AliasCheckState::Unknown),
            create_room_error: signal(None),
            create_room_busy: signal(false),
            alias_generation: Arc::new(AtomicU64::new(0)),
            messages: signal(Vec::new()),
            active_room: signal(None),
            active_room_name: signal(String::new()),
            message_text: signal(String::new()),
            typing_users: signal(Vec::new()),
            reply_to: signal(None),
            editing: signal(None),
            message_actions: signal(None),
            read_receipts: signal(None),
            pinned_ids: signal(Vec::new()),
            pinned_open: signal(false),
            pinned_details: signal(std::collections::HashMap::new()),
            report_target: signal(None),
            voice_playing: signal(None),
            voice_position: signal(0),
            attachment_busy: signal(None),
            voice_pending: std::cell::RefCell::new(None),
            seen_by_fetched: std::cell::RefCell::new(std::collections::HashSet::new()),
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

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut next = self.settings.get();
        let before = next.clone();
        f(&mut next);
        crate::settings_file::save_settings(&next);
        let font_changed = before.app_font != next.app_font;
        self.settings.set(next);
        crate::theme::apply(&self.settings.get());
        if font_changed {
            if matches!(
                self.settings.get().app_font,
                crate::settings::AppFontFamily::GoogleSansFlex
            ) {
                let _ = repose_text::register_font_as(
                    include_bytes!("../assets/fonts/google_sans_flex.ttf"),
                    "Open Sans",
                );
            } else {
                log::info!("switching back to the system font takes effect after restart");
            }
        }
    }

    pub fn active_user_id(&self) -> Option<String> {
        let active = self.active_account.get();
        self.accounts.get().iter()
            .find(|a| Some(&a.id) == active.as_ref())
            .map(|a| a.user_id.clone())
    }

    pub fn check_alias(&self, alias: &str) {
        let generation = self.alias_generation.fetch_add(1, Ordering::SeqCst) + 1;
        if alias.trim().is_empty() {
            self.alias_check.set(AliasCheckState::Unknown);
            return;
        }
        if !is_valid_alias(alias) {
            self.alias_check.set(AliasCheckState::Invalid);
            return;
        }
        self.alias_check.set(AliasCheckState::Checking);
        let _ = self.commands.send(Command::CheckRoomAlias {
            alias: alias.to_string(),
            generation,
        });
    }

    pub fn alias_generation_matches(&self, generation: u64) -> bool {
        self.alias_generation.load(Ordering::SeqCst) == generation
    }

    pub fn create_room(
        &self,
        name: Option<String>,
        topic: Option<String>,
        invitees: Vec<String>,
        is_public: bool,
        room_alias: Option<String>,
    ) {
        self.create_room_busy.set(true);
        self.create_room_error.set(None);
        let _ = self.commands.send(Command::CreateRoom {
            name,
            topic,
            invitees,
            is_public,
            room_alias,
        });
    }

    pub fn reload_accounts(&self) {
        let file = accounts::load_accounts(&self.data_dir);
        self.accounts.set(file.accounts);
        self.active_account.set(file.active_id);
    }

    pub fn toggle_room_selection(&self, room_id: &str) {
        let mut list = self.selected_rooms.get();
        if let Some(pos) = list.iter().position(|id| id == room_id) {
            list.remove(pos);
        } else {
            list.push(room_id.to_string());
        }
        self.selected_rooms.set(list);
    }

    pub fn clear_room_selection(&self) {
        self.selection_mode.set(false);
        self.selected_rooms.set(Vec::new());
    }

    pub fn start_room_selection(&self, room_id: &str) {
        self.selection_mode.set(true);
        self.selected_rooms.set(vec![room_id.to_string()]);
    }

    pub fn send_receipt_setting(&self) -> bool {
        self.settings.get().send_read_receipts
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

    pub fn push_route(&self, route: Route) {
        let mut stack = self.nav.get();
        stack.push(route);
        self.nav.set(stack);
    }

    pub fn replace_top_route(&self, route: Route) {
        let mut stack = self.nav.get();
        match stack.last_mut() {
            Some(top) => *top = route,
            None => stack.push(route),
        }
        self.nav.set(stack);
    }

    pub fn pop_route(&self) {
        let mut stack = self.nav.get();
        if stack.len() > 1 {
            stack.pop();
            self.nav.set(stack);
        }
    }

    pub fn current_route(&self) -> Option<Route> {
        self.nav.get().last().cloned()
    }

    pub fn maybe_fetch_room_meta(&self, room_ids: &[String]) {
        let mut key = room_ids.to_vec();
        key.sort();
        let key = key.join(",");
        if *self.meta_key.borrow() == key {
            return;
        }
        *self.meta_key.borrow_mut() = key;
        let _ = self.commands.send(Command::FetchRoomMeta {
            room_ids: room_ids.to_vec(),
        });
    }

    pub fn open_room(&self, room_id: &str, event_id: Option<String>) {
        let name = self
            .rooms
            .get()
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| room_id.to_string());
        self.active_room_name.set(name.clone());
        self.messages.set(Vec::new());
        self.active_room.set(Some(room_id.to_string()));
        self.typing_users.set(Vec::new());
        self.reply_to.set(None);
        self.editing.set(None);
        self.message_actions.set(None);
        self.read_receipts.set(None);
        self.pinned_ids.set(Vec::new());
        self.pinned_open.set(false);
        self.pinned_details.set(std::collections::HashMap::new());
        self.report_target.set(None);
        self.stop_voice_playback();
        self.seen_by_fetched.borrow_mut().clear();
        let route = Route::Room {
            room_id: room_id.to_string(),
            name,
            event_id,
        };
        let mut stack = self.nav.get();
        match stack.iter().rposition(|r| matches!(r, Route::Room { .. })) {
            Some(index) => {
                stack.truncate(index + 1);
                stack[index] = route;
            }
            None => stack.push(route),
        }
        self.nav.set(stack);
        let _ = self.commands.send(Command::OpenRoom {
            room_id: room_id.to_string(),
        });
        let _ = self.commands.send(Command::LoadPinned {
            room_id: room_id.to_string(),
        });
        if self.settings.get().send_read_receipts {
            let _ = self.commands.send(Command::MarkRead {
                room_id: room_id.to_string(),
                send_public_receipt: true,
            });
        }
    }

    pub fn clear_seen_by_fetched(&self, event_id: &str) {
        self.seen_by_fetched.borrow_mut().remove(event_id);
    }

    /// Fetch the seen-by list for a sent message at most once per session.
    pub fn maybe_fetch_seen_by(&self, room_id: &str, event_id: &str) {
        if event_id.is_empty() {
            return;
        }
        let mut fetched = self.seen_by_fetched.borrow_mut();
        if fetched.contains(event_id) {
            return;
        }
        fetched.insert(event_id.to_string());
        let _ = self.commands.send(Command::SeenBy {
            room_id: room_id.to_string(),
            event_id: event_id.to_string(),
        });
    }

    /// Toggle play/pause for a voice message, downloading it first when needed.
    pub fn toggle_voice(&self, event_id: &str, path: Option<&str>, attachment: Option<AttachmentInfo>) {
        if self.voice_playing.get().as_deref() == Some(event_id) {
            self.stop_voice_playback();
            return;
        }
        if let Some(path) = path {
            let _ = self.commands.send(Command::PlayVoice {
                event_id: event_id.to_string(),
                path: path.to_string(),
            });
            return;
        }
        let Some(attachment) = attachment else {
            return;
        };
        *self.voice_pending.borrow_mut() = Some(event_id.to_string());
        let _ = self.commands.send(Command::DownloadAttachment {
            key: event_id.to_string(),
            attachment,
            open_when_ready: false,
        });
    }

    pub fn stop_voice_playback(&self) {
        if self.voice_playing.get().is_some() {
            let _ = self.commands.send(Command::StopVoice);
        }
        self.voice_playing.set(None);
        self.voice_position.set(0);
    }

    pub fn take_voice_pending(&self) -> Option<String> {
        self.voice_pending.borrow_mut().take()
    }
}

pub fn is_valid_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn slugify_input(input: &str) -> String {
    input
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

pub fn slugify(input: &str) -> String {
    let mapped: String = input
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                c
            } else if c.is_whitespace() {
                '-'
            } else {
                ' '
            }
        })
        .collect();
    let mut out = String::with_capacity(mapped.len());
    let mut last_dash = false;
    for c in mapped.chars() {
        if c == ' ' {
            continue;
        }
        if c == '-' {
            if last_dash {
                continue;
            }
            last_dash = true;
            out.push('-');
        } else {
            last_dash = false;
            out.push(c);
        }
    }
    out.trim_matches('-').to_string()
}

fn restore_default_homeserver(accounts_file: &accounts::AccountsFile) -> String {
    accounts_file
        .active_id
        .as_deref()
        .and_then(|id| accounts_file.accounts.iter().find(|a| a.id == id))
        .map(|a| a.homeserver.clone())
        .unwrap_or_else(|| "https://matrix.org".to_string())
}

fn spawn_background(rx: Receiver<Command>, tx: Sender<Event>, probe_generation: Arc<AtomicU64>, cmd_tx_holder: Sender<Command>) {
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
        rt.block_on(background(rx, tx, probe_generation, cmd_tx_holder));
    });
}

fn start_forwarder<T>(
    rx: Receiver<T>,
    map: impl Fn(T) -> Event + Send + 'static,
    tx: Sender<Event>,
    guard: SessionGuard,
) where
    T: Send + 'static,
{
    std::thread::spawn(move || {
        while let Ok(item) = rx.recv() {
            if !guard.is_current() {
                break;
            }
            if tx.send(map(item)).is_err() {
                break;
            }
        }
    });
}

fn begin_session(generation: &Arc<AtomicU64>) -> SessionGuard {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    SessionGuard::new(generation.clone(), id)
}

fn start_sync_state(core: &Arc<CoreClient>, tx: &Sender<Event>, guard: SessionGuard) {
    let core = core.clone();
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<SyncStateUpdate>();
    let spawn_guard = guard.clone();
    tokio::spawn(async move {
        run_sync_state(core, upd_tx, spawn_guard).await;
    });
    start_forwarder(
        upd_rx,
        |upd| match upd {
            SyncStateUpdate::State(state) => Event::SyncStateChanged(state),
        },
        tx.clone(),
        guard,
    );
}

fn start_room_list(core: &Arc<CoreClient>, store_dir: PathBuf, tx: &Sender<Event>, guard: SessionGuard) {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<RoomListUpdate>();
    let core2 = core.clone();
    let spawn_guard = guard.clone();
    tokio::spawn(async move {
        run_room_list(core2, store_dir, upd_tx, spawn_guard).await;
    });
    start_forwarder(
        upd_rx,
        |upd| match upd {
            RoomListUpdate::Reset(items) => Event::RoomsReset(items),
            RoomListUpdate::Error(msg) => Event::RoomListFailed(msg),
        },
        tx.clone(),
        guard,
    );
}

fn start_typing(core: &Arc<CoreClient>, room_id: String, tx: &Sender<Event>, guard: SessionGuard) {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<TypingUpdate>();
    let core2 = core.clone();
    let spawn_guard = guard.clone();
    tokio::spawn(async move {
        run_typing(core2, room_id, upd_tx, spawn_guard).await;
    });
    start_forwarder(
        upd_rx,
        |upd| match upd {
            TypingUpdate::Users(room_id, users) => Event::TypingUsers { room_id, users },
        },
        tx.clone(),
        guard,
    );
}

fn start_timeline(core: &Arc<CoreClient>, room_id: String, tx: &Sender<Event>, guard: SessionGuard) {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<TimelineUpdate>();
    let core2 = core.clone();
    let spawn_guard = guard.clone();
    tokio::spawn(async move {
        run_timeline(core2, room_id, upd_tx, spawn_guard).await;
    });
    start_forwarder(
        upd_rx,
        |upd| match upd {
            TimelineUpdate::Diff(room_id, diff) => Event::TimelineDiff { room_id, diff },
            TimelineUpdate::Error(msg) => Event::TimelineFailed(msg),
        },
        tx.clone(),
        guard,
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
    generation: &Arc<AtomicU64>,
) -> (Arc<CoreClient>, SessionGuard) {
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

    let guard = begin_session(generation);
    mages_core::spawn_session_supervision(core.clone(), store_dir.to_path_buf());
    start_sync_state(core, tx, guard.clone());
    start_room_list(core, store_dir.to_path_buf(), tx, guard.clone());
    let _ = tx.send(Event::Connected {
        user_id: user_id.clone(),
        restored: false,
    });
    (core.clone(), guard)
}

async fn restore_active(base: &Path, tx: &Sender<Event>, generation: &Arc<AtomicU64>) -> Option<(String, Arc<CoreClient>, SessionGuard)> {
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
                    let guard = begin_session(generation);
                    mages_core::spawn_session_supervision(core.clone(), store_dir.clone());
                    start_sync_state(&core, tx, guard.clone());
                    start_room_list(&core, store_dir, tx, guard.clone());
                    let _ = tx.send(Event::Connected {
                        user_id,
                        restored: true,
                    });
                    Some((active, core, guard))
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
    generation: &Arc<AtomicU64>,
) -> Option<(String, Arc<CoreClient>, SessionGuard)> {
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
            let (core, guard) = finish_login_account(base, &account_id, &core, &store_dir, tx, generation);
            Some((account_id, core, guard))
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
    generation: &Arc<AtomicU64>,
) -> Option<(String, Arc<CoreClient>, SessionGuard)> {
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
            let (core, guard) = finish_login_account(base, &account_id, &core, &store_dir, tx, generation);
            Some((account_id, core, guard))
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
    generation: &Arc<AtomicU64>,
) -> Option<(String, Arc<CoreClient>, SessionGuard)> {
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
            let (core, guard) = finish_login_account(base, &account_id, &core, &store_dir, tx, generation);
            Some((account_id, core, guard))
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("OAuth sign-in failed: {e}")));
            None
        }
    }
}

async fn background(rx: Receiver<Command>, tx: Sender<Event>, probe_generation: Arc<AtomicU64>, cmd_tx_holder: Sender<Command>) {
    let base = base_store_dir();
    let session_generation = Arc::new(AtomicU64::new(0));
    let restored = restore_active(&base, &tx, &session_generation).await;
    let mut session_guard: Option<SessionGuard> = restored.as_ref().map(|(_, _, g)| g.clone());
    let mut session: Option<(String, Arc<CoreClient>)> = restored.map(|(id, core, _)| (id, core));
    let mut qr_session: Option<(String, QrLoginSession)> = None;
    let mut voice_stop: Option<Arc<std::sync::atomic::AtomicBool>> = None;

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
                let result = login_password(
                    homeserver, kind, identifier, country, password, &base, &tx, &session_generation,
                )
                .await;
                if let Some((id, core, guard)) = result {
                    session_guard = Some(guard);
                    session = Some((id, core));
                }
            }
            Command::LoginSso { homeserver } => {
                if let Some((id, core, guard)) = login_sso(homeserver, &base, &tx, &session_generation).await {
                    session_guard = Some(guard);
                    session = Some((id, core));
                }
            }
            Command::LoginOauth { homeserver } => {
                if let Some((id, core, guard)) = login_oauth(homeserver, &base, &tx, &session_generation).await {
                    session_guard = Some(guard);
                    session = Some((id, core));
                }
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
                                let session_generation_qr = session_generation.clone();
                                let cmd_tx_qr = cmd_tx_holder.clone();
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
                                                let (core, guard) = finish_login_account(
                                                    &base2,
                                                    &account_id2,
                                                    &core2,
                                                    &store_dir2,
                                                    &tx2,
                                                    &session_generation_qr,
                                                );
                                                let _ = cmd_tx_qr.send(Command::SessionReady {
                                                    id: account_id2.clone(),
                                                    core,
                                                    guard,
                                                });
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
            Command::MarkRead { room_id, send_public_receipt } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.mark_read(room_id, send_public_receipt).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::MarkUnread { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.set_mark_unread(room_id, true).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::SetRoomFavourite { room_id, value } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.set_room_favourite(room_id, value).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::SetRoomLowPriority { room_id, value } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.set_room_low_priority(room_id, value).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::SetRoomMuted { room_id, muted } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let mode = if muted {
                            mages_core::FfiRoomNotificationMode::Mute
                        } else {
                            mages_core::FfiRoomNotificationMode::AllMessages
                        };
                        if let Err(e) = core.set_room_notification_mode(room_id, mode).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::AcceptInvite { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.accept_invite(room_id).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::DeclineInvite {
                room_id,
                block_user,
                report_room,
                reason,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let inviter = if block_user {
                            core.room_inviter(room_id.clone()).await.ok().flatten()
                        } else {
                            None
                        };
                        if let Err(e) = core.leave_room(room_id.clone()).await {
                            let _ = tx2.send(Event::InviteActionDone {
                                success: false,
                                message: Some(format!("{e}")),
                            });
                            return;
                        }
                        if let Some(user) = inviter {
                            let _ = core.ignore_user(user).await;
                        }
                        if report_room {
                            let reason = reason.trim();
                            let reason = if reason.is_empty() {
                                None
                            } else {
                                Some(reason.to_string())
                            };
                            let _ = core.report_room(room_id, reason).await;
                        }
                        let _ = tx2.send(Event::InviteActionDone {
                            success: true,
                            message: None,
                        });
                    });
                }
            }
            Command::LeaveRooms { room_ids } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        for rid in room_ids {
                            if let Err(e) = core.leave_room(rid).await {
                                let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::FetchRoomInviter { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let inviter = core.room_inviter(room_id.clone()).await.ok().flatten();
                        let name = match inviter {
                            Some(user_id) => core
                                .get_user_profile(user_id)
                                .await
                                .ok()
                                .and_then(|user| user.display_name),
                            None => None,
                        };
                        let _ = tx2.send(Event::InviterReady { room_id, name });
                    });
                }
            }
            Command::RefreshSync => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        core.ensure_sync_active().await;
                    });
                }
            }
            Command::CheckRoomAlias { alias, generation } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let server_domain = core
                        .sdk
                        .user_id()
                        .map(|u| u.server_name().to_string())
                        .unwrap_or_default();
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                        let full = format!("#{alias}:{server_domain}");
                        let resolved = core.resolve_room_id(full).await.ok().flatten();
                        let state = if resolved.is_some() {
                            AliasCheckState::Taken
                        } else {
                            AliasCheckState::Available
                        };
                        let _ = tx2.send(Event::AliasCheckResult { generation, state });
                    });
                }
            }
            Command::CreateRoom {
                name,
                topic,
                invitees,
                is_public,
                room_alias,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        match core.create_room(name, topic, invitees, is_public, room_alias).await {
                            Ok(room_id) => {
                                let _ = tx2.send(Event::RoomCreated { room_id });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::RoomCreateFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::FetchRoomMeta { room_ids } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let parents = core.rooms_parent_spaces(room_ids.clone()).await;
                        let _ = tx2.send(Event::ParentSpacesReady(parents));
                        if room_ids.is_empty() {
                            return;
                        }
                        match core.fetch_room_heroes(room_ids).await {
                            Ok(heroes) => {
                                let _ = tx2.send(Event::RoomHeroesReady(heroes));
                            }
                            Err(e) => {
                                log::warn!("room heroes fetch failed: {e}");
                            }
                        }
                    });
                }
            }
            Command::OpenRoom { room_id } => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    start_timeline(core, room_id.clone(), &tx, guard.clone());
                    start_typing(core, room_id, &tx, guard.clone());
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
            Command::React { room_id, event_id, key } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.react(room_id, event_id, key, None).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::RedactEvent { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.redact(room_id, event_id, None).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::EditMessage { room_id, event_id, body } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let formatted = crate::components::markdown::parse_composer_markdown(&body)
                        .map(|parsed| parsed.formatted_body);
                    tokio::spawn(async move {
                        if let Err(e) = core.edit(room_id, event_id, body, formatted).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::SendReply { room_id, body, formatted_body, reply_to_event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.reply(room_id, reply_to_event_id, body, formatted_body).await {
                            log::error!("reply send failed: {e}");
                        }
                    });
                }
            }
            Command::SendMarkdownMessage { room_id, body, formatted_body } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.send_message(room_id, body, formatted_body).await {
                            log::error!("send failed: {e}");
                        }
                    });
                }
            }
            Command::SendThreadText { room_id, root_event_id, body } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let formatted = crate::components::markdown::parse_composer_markdown(&body)
                        .map(|parsed| parsed.formatted_body);
                    tokio::spawn(async move {
                        if let Err(e) = core
                            .send_thread_text(room_id, root_event_id, body, None, None, formatted)
                            .await
                        {
                            log::error!("thread send failed: {e}");
                        }
                    });
                }
            }
            Command::PaginateBack { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        let _ = core.paginate_backwards(room_id, 20).await;
                    });
                }
            }
            Command::SeenBy { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        match core.seen_by_for_event(room_id, event_id.clone(), 20).await {
                            Ok(entries) => {
                                let _ = tx2.send(Event::SeenByReady { event_id, entries });
                            }
                            Err(_) => {
                                let _ = tx2.send(Event::SeenByFailed { event_id });
                            }
                        }
                    });
                }
            }
            Command::RetrySend { room_id, txn_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if !core.retry_by_txn(room_id, txn_id).await {
                            let _ = tx2.send(Event::RoomActionFailed(
                                "could not retry the message".to_string(),
                            ));
                        }
                    });
                }
            }
            Command::SetTyping { room_id, typing } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    tokio::spawn(async move {
                        let _ = core.set_typing(room_id, typing).await;
                    });
                }
            }
            Command::ReportContent { room_id, event_id, reason } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let reason = reason.trim();
                        let reason = if reason.is_empty() {
                            None
                        } else {
                            Some(reason.to_string())
                        };
                        match core.report_content(room_id, event_id, None, reason).await {
                            Ok(()) => {
                                let _ = tx2.send(Event::MutationDone);
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::PinEvent { room_id, event_id, pin } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let current = core.get_pinned_events(room_id.clone()).await.unwrap_or_default();
                        let mut next = current.clone();
                        if pin {
                            if !next.contains(&event_id) {
                                next.push(event_id.clone());
                            }
                        } else {
                            next.retain(|id| id != &event_id);
                        }
                        if next != current {
                            if let Err(e) = core.set_pinned_events(room_id.clone(), next).await {
                                let _ = tx2.send(Event::PinFailed(format!("{e}")));
                                return;
                            }
                        }
                        let ids = core.get_pinned_events(room_id.clone()).await.unwrap_or_default();
                        let _ = tx2.send(Event::PinnedReady { room_id, ids });
                    });
                }
            }
            Command::LoadPinned { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        match core.get_pinned_events(room_id.clone()).await {
                            Some(ids) => {
                                let _ = tx2.send(Event::PinnedReady { room_id, ids });
                            }
                            None => {
                                let _ = tx2.send(Event::PinnedFailed(
                                    "could not load pinned messages".to_string(),
                                ));
                            }
                        }
                    });
                }
            }
            Command::FetchEventDetails { room_id, event_id, key } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        let event = core.event_details(room_id, event_id).await.ok().flatten();
                        let _ = tx2.send(Event::EventDetailsReady { key, event });
                    });
                }
            }
            Command::DownloadAttachment { key, attachment, open_when_ready } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let base2 = base.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        match core.download_attachment(&attachment).await {
                            Ok(bytes) => {
                                let dir = base2.join("cache").join("attachments");
                                if let Err(e) = std::fs::create_dir_all(&dir) {
                                    let _ = tx2.send(Event::AttachmentDownloadFailed { key });
                                    log::error!("attachment cache dir failed: {e}");
                                    return;
                                }
                                let ext = attachment_extension(&attachment);
                                let path = dir.join(format!("{}.{}", sanitize_filename(&key), ext));
                                if !path.exists() {
                                    if let Err(e) = std::fs::write(&path, &bytes) {
                                        log::error!("attachment write failed: {e}");
                                        let _ = tx2.send(Event::AttachmentDownloadFailed { key });
                                        return;
                                    }
                                }
                                let _ = tx2.send(Event::AttachmentDownloaded {
                                    key,
                                    path: path.to_string_lossy().into_owned(),
                                    open_when_ready,
                                });
                            }
                            Err(e) => {
                                log::warn!("attachment download failed: {e}");
                                let _ = tx2.send(Event::AttachmentDownloadFailed { key });
                            }
                        }
                    });
                } else {
                    let _ = tx.send(Event::AttachmentDownloadFailed { key });
                }
            }
            Command::PlayVoice { event_id, path } => {
                if let Some(flag) = voice_stop.take() {
                    flag.store(true, Ordering::SeqCst);
                }
                let tx2 = tx.clone();
                let flag = Arc::new(AtomicBool::new(false));
                voice_stop = Some(flag.clone());
                std::thread::spawn(move || {
                    let Ok(file) = std::fs::File::open(&path) else {
                        let _ = tx2.send(Event::RoomActionFailed(
                            "could not open the audio file".to_string(),
                        ));
                        return;
                    };
                    let Ok(stream) = rodio::DeviceSinkBuilder::open_default_sink() else {
                        let _ = tx2.send(Event::RoomActionFailed(
                            "audio output is unavailable".to_string(),
                        ));
                        return;
                    };
                    let player = rodio::Player::connect_new(stream.mixer());
                    let decoder = match rodio::Decoder::try_from(file) {
                        Ok(decoder) => decoder,
                        Err(_) => {
                            let _ = tx2.send(Event::RoomActionFailed(
                                "this audio format cannot be played".to_string(),
                            ));
                            return;
                        }
                    };
                    player.append(decoder);
                    let _ = tx2.send(Event::VoiceTick {
                        event_id: event_id.clone(),
                        position_ms: 0,
                    });
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        if flag.load(Ordering::SeqCst) {
                            player.stop();
                            break;
                        }
                        if player.empty() {
                            break;
                        }
                        let position_ms = player.get_pos().as_millis() as u64;
                        if tx2
                            .send(Event::VoiceTick {
                                event_id: event_id.clone(),
                                position_ms,
                            })
                            .is_err()
                        {
                            player.stop();
                            return;
                        }
                    }
                    player.stop();
                    drop(stream);
                    let _ = tx2.send(Event::VoiceEnded);
                });
            }
            Command::StopVoice => {
                if let Some(flag) = voice_stop.take() {
                    flag.store(true, Ordering::SeqCst);
                }
            }
            Command::VotePoll { room_id, event_id, answers } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.send_poll_response(room_id, event_id, answers).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::EndPoll { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = core.send_poll_end(room_id, event_id).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::SessionReady { id, core, guard } => {
                session_guard = Some(guard);
                session = Some((id, core));
            }
            Command::SwitchAccount { account_id } => {
                if session.as_ref().is_some_and(|(id, _)| id == &account_id) {
                    continue;
                }
                if let Some((_, core)) = session.take() {
                    if let Some(svc) = core
                        .sync_service
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .cloned()
                    {
                        let _ = svc.stop().await;
                    }
                }
                session_generation.fetch_add(1, Ordering::SeqCst);
                let mut file = accounts::load_accounts(&base);
                if file.accounts.iter().any(|a| a.id == account_id) {
                    file.active_id = Some(account_id.clone());
                    accounts::save_accounts(&base, &file);
                    let restored = restore_active(&base, &tx, &session_generation).await;
                    session_guard = restored.as_ref().map(|(_, _, g)| g.clone());
                    session = restored.map(|(id, core, _)| (id, core));
                    if session.is_none() {
                        let _ = tx.send(Event::LoggedOut);
                    }
                }
            }
            Command::RemoveAccount { account_id } => {
                let was_active = session.as_ref().is_some_and(|(id, _)| id == &account_id);
                if was_active {
                    session_generation.fetch_add(1, Ordering::SeqCst);
                    if let Some((_, core)) = session.take() {
                        if let Some(svc) = core
                            .sync_service
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                            .cloned()
                        {
                            let _ = svc.stop().await;
                        }
                    }
                }
                let mut file = accounts::load_accounts(&base);
                let removed_active = file.active_id.as_deref() == Some(account_id.as_str());
                file.accounts.retain(|a| a.id != account_id);
                if removed_active {
                    file.active_id = file.accounts.first().map(|a| a.id.clone());
                }
                accounts::save_accounts(&base, &file);
                let _ = remove_account_data(&base, &account_id);
                if was_active {
                    let restored = restore_active(&base, &tx, &session_generation).await;
                    session_guard = restored.as_ref().map(|(_, _, g)| g.clone());
                    session = restored.map(|(id, core, _)| (id, core));
                    if session.is_none() {
                        let _ = tx.send(Event::LoggedOut);
                    }
                } else {
                    let _ = tx.send(Event::AccountsChanged);
                }
            }
            Command::Logout => {
                session_guard = None;
                session_generation.fetch_add(1, Ordering::SeqCst);
                if let Some((account_id, ref core)) = session.take() {
                    if let Some(svc) = core
                        .sync_service
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .cloned()
                    {
                        let _ = svc.stop().await;
                    }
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

fn sanitize_filename(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn attachment_extension(attachment: &AttachmentInfo) -> String {
    if let Some(name) = &attachment.file_name {
        if let Some(ext) = name.rsplit('.').next() {
            if ext.len() <= 10 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                return ext.to_ascii_lowercase();
            }
        }
    }
    match attachment.mime.as_deref() {
        Some("image/png") => "png".to_string(),
        Some("image/jpeg") => "jpg".to_string(),
        Some("image/gif") => "gif".to_string(),
        Some("image/webp") => "webp".to_string(),
        Some("image/apng") => "apng".to_string(),
        Some("video/mp4") => "mp4".to_string(),
        Some("audio/ogg") | Some("application/ogg") => "ogg".to_string(),
        Some("audio/mpeg") => "mp3".to_string(),
        Some("audio/mp4") | Some("audio/x-m4a") => "m4a".to_string(),
        Some("audio/wav") | Some("audio/x-wav") => "wav".to_string(),
        Some("application/pdf") => "pdf".to_string(),
        _ => "bin".to_string(),
    }
}
