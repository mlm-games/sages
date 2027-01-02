use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use crossbeam_channel::{Receiver, Sender};
use futures_core::Stream;
use repose_core::prelude::*;
use repose_core::signal::signal;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use web_time::{Duration, Instant};

use repose_core::{ImageHandle, RenderContext};
use sages_core::driver::{
    LiveLocationUpdate, RoomListPagination, RoomListUpdate, SessionGuard, SyncStateUpdate,
    TimelineUpdate, TypingUpdate, run_room_list, run_sync_state, run_thread_timeline, run_timeline,
    run_typing,
};
pub(crate) use sages_core::task_spawn::DetachedHandle;
use sages_protocol::{
    Attachment as ProtocolAttachment, AttachmentKind as ProtocolAttachmentKind, Capabilities,
    Chat as ProtocolChat, Credentials, Message as ProtocolMessage, ProtocolKind,
    SendMessage as ProtocolSendMessage,
};
#[cfg(not(target_family = "wasm"))]
use sages_sdk::IrcLoginOptions;
use sages_sdk::{SagesSdk, SdkAccount, SdkEvent};

#[cfg(not(target_family = "wasm"))]
pub(crate) fn spawn_detached<F>(fut: F) -> DetachedHandle
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    sages_core::task_spawn::spawn_detached(fut)
}

#[cfg(target_family = "wasm")]
pub(crate) fn spawn_detached<F>(fut: F) -> DetachedHandle
where
    F: std::future::Future<Output = ()> + 'static,
{
    sages_core::task_spawn::spawn_detached(fut)
}
use sages_core::qr_login::{QrLoginEvent, QrLoginSession, QrMatrix};
use sages_core::{AttachmentInfo, ImagePackSummary, SeenByEntry, ThreadUnreadCount};
use sages_core::{ConnectionState, RoomHeroInfo, SpaceParentInfo};
use sages_core::{CoreClient, OwnReceipt, TimelineDiffKind};
use sages_core::{HomeserverLoginDetails, MessageEvent, MessageSendType, RoomListEntry};

use crate::accounts::{self, StoredAccount};
use crate::settings::Settings;
use sretch::loader::{
    Decoded, IMAGE_DISK_CACHE_BYTES, MAX_ANIMATED_IMAGES, RETRY_DELAYS_MS, RequestGate,
    thumbnail_png,
};
use sretch::{DecodedAnimation, ImageCache, MAX_ANIMATION_BYTES};

#[derive(Clone)]
pub(crate) struct EventSender(Sender<Event>);

static ROOM_LIST_PAGINATION: LazyLock<RoomListPagination> =
    LazyLock::new(RoomListPagination::default);

impl EventSender {
    pub(crate) fn send(&self, event: Event) -> Result<(), crossbeam_channel::SendError<Event>> {
        self.0.send(event)?;
        crate::platform::wake_event_loop();
        Ok(())
    }
}

struct UploadProgress {
    tx: EventSender,
    index: usize,
    total: usize,
    file_name: String,
    room_id: String,
    txn_id: String,
}

impl sages_core::ProgressObserver for UploadProgress {
    fn on_progress(&self, sent: u64, total: Option<u64>) {
        let _ = self.tx.send(Event::AttachmentUploadProgress {
            index: self.index,
            total: self.total,
            file_name: self.file_name.clone(),
            sent,
            total_bytes: total,
            room_id: self.room_id.clone(),
            txn_id: self.txn_id.clone(),
        });
    }
}

struct DownloadProgress {
    key: String,
    tx: EventSender,
    last_percent: AtomicU8,
}

impl sages_core::ProgressObserver for DownloadProgress {
    fn on_progress(&self, sent: u64, total: Option<u64>) {
        let Some(total) = total.filter(|total| *total > 0) else {
            return;
        };
        let percent = ((sent.min(total) as u128 * 100) / total as u128) as u8;
        if self.last_percent.swap(percent, Ordering::Relaxed) == percent {
            return;
        }
        let _ = self.tx.send(Event::AttachmentDownloadProgress {
            key: self.key.clone(),
            sent,
            total: Some(total),
        });
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    Connect,
    Rooms,
    Room {
        room_id: String,
        name: String,
        event_id: Option<String>,
    },
    Thread {
        room_id: String,
        root_event_id: String,
        room_name: String,
        focused_event_id: Option<String>,
    },
    Security,
    Discover,
    Search,
    Spaces,
    SpaceDetail {
        space_id: String,
        name: String,
    },
    SpaceSettings {
        space_id: String,
    },
    RoomInfo {
        room_id: String,
    },
    MediaGallery {
        room_id: String,
    },
    NotificationRules,
    MediaCache,
    Bookmarks,
    Wallpaper,
    RoomWallpaper {
        room_id: String,
    },
    MessageMenu,
    QuickReactions,
    ImagePackEditor {
        room_id: String,
    },
    ForwardPicker {
        room_id: String,
        event_ids: Vec<String>,
    },
    ShareReceiver,
    JoinRoom(crate::matrix_links::RoomLink),
    Settings,
    About,
    DeveloperTools,
}

#[derive(Clone, Copy)]
pub enum BrowserLogin {
    Sso,
    OAuth,
}

#[derive(Clone, Default)]
struct AccountUiSnapshot {
    nav: Vec<Route>,
    active_room: Option<String>,
    active_room_name: String,
    thread_root_id: Option<String>,
    message_text: String,
    reply_to: Option<MessageEvent>,
    editing: Option<MessageEvent>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AliasCheckState {
    Unknown,
    Checking,
    Available,
    Taken,
    Invalid,
}

#[derive(Clone, PartialEq)]
pub enum LocationViewer {
    Static { lat: f64, lon: f64 },
    Live { room_id: String },
}

#[derive(Clone, Debug)]
pub struct IncomingCall {
    pub room_id: String,
    pub event_id: String,
    pub caller_id: String,
    pub caller_name: String,
    pub caller_avatar_url: Option<String>,
    pub room_name: String,
    pub expires_at_ms: u64,
    pub ts_ms: u64,
    pub is_voice_only: bool,
}

pub fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub const INCOMING_CALL_TIMEOUT_MS: u64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoomTypeFilter {
    All,
    Favourites,
    Groups,
    Dms,
    Invites,
    SendLater,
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

/// Media events fetched per gallery page.
pub const MEDIA_GALLERY_PAGE: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CredentialPurpose {
    Unlock,
    DisableLock,
}

pub struct ThreadDraft {
    pub text: String,
    pub reply: Option<MessageEvent>,
}

pub enum Command {
    #[cfg(feature = "calls")]
    StartCall {
        room_id: String,
        room_name: String,
        attempt: u64,
        intent: sages_core::ElementCallIntent,
    },
    DeclineRinging {
        room_id: String,
        account: Option<String>,
    },
    DeclineCall {
        room_id: String,
        event_id: String,
    },
    OpenMatrixLink(crate::matrix_links::MatrixLink),
    SharedIntent(crate::platform::SharedIntent),
    Verify {
        user: String,
        device: Option<String>,
        incoming: Option<String>,
    },
    RespondSas {
        user: String,
        flow: String,
        matches: bool,
        action: &'static str,
    },
    SessionJob(crate::request::SessionJob),
    Scheduled(crate::components::scheduled::Operation),
    RefreshServerScheduled {
        account: String,
        revision: u64,
    },
    OpenScheduledRoom {
        room_id: String,
        fallback: String,
    },
    SetInviteBlocking(bool),
    SetMediaPreviews(sages_core::MediaPreviewMode),
    SetAutoDownloadRules {
        rules: sages_core::MediaAutoDownloadRules,
    },
    SetAutoDownloadNetwork {
        metered: bool,
        roaming: bool,
    },
    ProbeHomeserver {
        homeserver: String,
        generation: u64,
    },
    RequestLocalNetworkPermission,
    LoginPassword {
        homeserver: String,
        kind: PasswordLoginKind,
        identifier: String,
        country: String,
        password: String,
    },
    LoginInBrowser {
        homeserver: String,
        method: BrowserLogin,
        cancelled: oneshot::Receiver<()>,
        attempt: u64,
        browser_generation: Arc<AtomicU64>,
    },
    FinishBrowserLogin {
        attempt: u64,
        browser_generation: Arc<AtomicU64>,
        result: Result<(String, Arc<CoreClient>, PathBuf), String>,
    },
    StartQrLogin {
        homeserver: String,
    },
    CancelQrLogin,
    QrFinished {
        discard: bool,
    },
    SubmitQrCheckCode {
        code: u8,
    },
    OpenRoom {
        revision: u64,
        room_id: String,
    },
    LoadChatPermissions {
        room_id: String,
    },
    SendMessage {
        room_id: String,
        body: String,
        thread_root: Option<String>,
        account: Option<String>,
    },
    LocalThumbnail {
        key: String,
        path: crate::platform::PickedFile,
    },
    LoadImage {
        key: String,
        source: ImageSource,
        animate: bool,
    },
    Logout,
    MarkRead {
        room_id: String,
        thread_root: Option<String>,
        send_public_receipt: bool,
        account: Option<String>,
    },
    MarkReadAt {
        room_id: String,
        event_id: String,
        timestamp_ms: u64,
        send_public_receipt: bool,
    },
    LoadThreadUnread {
        room_id: String,
    },
    MarkUnread {
        room_id: String,
    },
    SetRoomFavourite {
        room_id: String,
        value: bool,
    },
    SetRoomLowPriority {
        room_id: String,
        value: bool,
    },
    SetRoomMuted {
        room_id: String,
        muted: bool,
    },
    AcceptInvite {
        room_id: String,
    },
    DeclineInvite {
        room_id: String,
        block_user: bool,
        report_room: bool,
        reason: String,
    },
    LeaveRooms {
        room_ids: Vec<String>,
    },
    FetchRoomInviter {
        room_id: String,
    },
    FetchRoomMeta {
        room_ids: Vec<String>,
    },
    RefreshSync,
    ResumeSending(SessionGuard),
    SwitchAccount {
        account_id: String,
        persist_default: bool,
        route: Option<Route>,
    },
    SdkLogin {
        protocol: ProtocolKind,
        user: String,
        secret: String,
    },
    #[cfg(not(target_family = "wasm"))]
    IrcLogin {
        account_id: Option<String>,
        options: IrcLoginOptions,
    },
    SdkChats,
    SdkMessages {
        chat_id: String,
        before: Option<String>,
    },
    SdkSend {
        chat_id: String,
        body: String,
        formatted_body: Option<String>,
        reply_to: Option<String>,
        thread_root: Option<String>,
    },
    SdkSendAttachments {
        chat_id: String,
        thread_root: Option<String>,
        items: Vec<AttachmentUi>,
        caption: Option<String>,
        formatted_caption: Option<String>,
        reply_to_event_id: Option<String>,
    },
    SdkEdit {
        chat_id: String,
        message_id: String,
        body: String,
    },
    SdkMarkRead {
        chat_id: String,
        message_id: String,
    },
    SdkSetTyping {
        chat_id: String,
        typing: bool,
    },
    SdkReact {
        chat_id: String,
        message_id: String,
        key: String,
        remove: bool,
    },
    RemoveAccount {
        account_id: String,
    },
    SignInAgain {
        account_id: String,
    },
    SessionReady {
        id: String,
        core: Arc<CoreClient>,
        guard: SessionGuard,
    },
    CheckRoomAlias {
        alias: String,
        generation: u64,
    },
    CreateRoom {
        name: Option<String>,
        topic: Option<String>,
        invitees: Vec<String>,
        is_public: bool,
        room_alias: Option<String>,
        space_id: Option<String>,
    },
    React {
        room_id: String,
        event_id: String,
        key: String,
        shortcode: Option<String>,
        thread_root_event_id: Option<String>,
    },
    RedactEvent {
        room_id: String,
        event_id: String,
    },
    RedactEvents {
        room_id: String,
        event_ids: Vec<String>,
    },
    EditMessage {
        room_id: String,
        event_id: String,
        body: String,
        formatted_body: Option<String>,
        is_caption: bool,
        is_emote: bool,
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
    ShareLiveLocation {
        room_id: String,
        duration_minutes: u32,
    },
    StopLiveLocation {
        room_id: String,
    },
    SendPickedLocation {
        room_id: String,
        lat: f64,
        lon: f64,
    },
    RequestCurrentLocation,
    SendTypedMessage {
        revision: u64,
        account: Option<String>,
        draft: Option<Box<ThreadDraft>>,
        room_id: String,
        body: String,
        formatted_body: Option<String>,
        send_type: MessageSendType,
        thread_root: Option<String>,
        reply_to: Option<String>,
    },
    SlashAction {
        room_id: String,
        action: crate::components::slash_commands::SlashAction,
    },
    SetPresence {
        state: crate::settings::PresenceMode,
        status_msg: Option<String>,
    },
    SetLiveLocationMinDistance(f64),
    ThemeChanged,
    NotificationPermissionResult(bool),
    RequestRecordAudioPermission,
    SetScreenSecurity(bool),
    PushReceived,
    PushPayload(String),
    PushEndpointReceived(String),
    RegisterPusher {
        source: crate::notifications::Source,
        lang: String,
        force: bool,
    },
    PaginateBack {
        room_id: String,
    },
    LoadMoreRooms,
    SeenBy {
        room_id: String,
        event_id: String,
    },
    RetrySend {
        room_id: String,
        txn_id: String,
    },
    CancelSend {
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
    FetchLinkPreview {
        event_id: String,
        url: String,
    },
    LoadRoomProfile {
        room_id: String,
    },
    DownloadAttachment {
        key: String,
        attachment: AttachmentInfo,
        destination: AttachmentDownload,
    },
    PlayVoice {
        event_id: String,
        path: String,
        speed: f32,
    },
    StopVoice,
    SetVoiceSpeed(f32),
    SeekVoice {
        position_ms: u64,
    },
    SendAttachments {
        revision: u64,
        account: Option<String>,
        room_id: String,
        thread_root: Option<String>,
        items: Vec<AttachmentUi>,
        caption: Option<String>,
        formatted_caption: Option<String>,
        reply_to_event_id: Option<String>,
    },
    VotePoll {
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    },
    EndPoll {
        room_id: String,
        event_id: String,
    },
    IgnoreUser {
        user_id: String,
    },
    LoadBookmarks,
    ToggleBookmark {
        room_id: String,
        room_name: String,
        event_id: String,
        sender: Option<String>,
        preview: String,
        timestamp_ms: u64,
    },
    RemoveBookmark {
        room_id: String,
        event_id: String,
    },
    SearchMessages {
        query: String,
        room_id: Option<String>,
        generation: u64,
    },
    LoadMoreSearch {
        query: String,
        room_id: Option<String>,
        offset: u32,
        generation: u64,
    },
    CloseThread,
    OpenThread {
        revision: u64,
        room_id: String,
        root_event_id: String,
    },
    MarkThreadReadAt {
        revision: u64,
        timestamp_ms: u64,
        room_id: String,
        root_event_id: String,
        event_id: String,
        send_public_receipt: bool,
    },
    LoadRoomInfo {
        room_id: String,
    },
    LoadNotificationSettings,
    LoadWallpaper {
        room_id: Option<String>,
    },
    SetWallpaperImage {
        mxc_url: String,
        room_id: Option<String>,
    },
    UploadWallpaperImage {
        path: crate::platform::PickedFile,
        mime: String,
        room_id: Option<String>,
    },
    SetWallpaperOpacity {
        opacity: f32,
        room_id: Option<String>,
    },
    SetWallpaperBlur {
        blur: f32,
        room_id: Option<String>,
    },
    RemoveWallpaper {
        room_id: Option<String>,
    },
    DisableWallpaperForRoom {
        room_id: String,
    },
    LoadSpaces,
    CreateSpace {
        name: String,
        topic: Option<String>,
        is_public: bool,
        invitees: Vec<String>,
    },
    LoadSpaceHierarchy {
        space_id: String,
        from: Option<String>,
        generation: u64,
    },
    LoadMediaCache {
        room_id: Option<String>,
    },
    ClearMediaCache {
        room_id: Option<String>,
    },
    ClearMediaType {
        kind: String,
    },
    ClearMediaUris {
        uris: Vec<String>,
    },
    LoadMediaGallery {
        room_id: String,
        limit: usize,
    },
    SendSticker {
        room_id: String,
        mxc_url: String,
        body: String,
        info_json: Option<String>,
        thread_root_event_id: Option<String>,
    },
    ForwardEvents {
        source_room_id: String,
        event_ids: Vec<String>,
        target_room_ids: Vec<String>,
        comment: Option<String>,
        attachments: Vec<ForwardAttachment>,
    },
    JoinRoomById {
        room_id_or_alias: String,
    },
    LoadPublicRooms {
        search: String,
    },
    SetPushRuleEnabled {
        kind: sages_core::FfiPushRuleKind,
        rule_id: String,
        enabled: bool,
    },
    SetReactionNotifications {
        enabled: bool,
    },
    SetDefaultNotificationMode {
        is_encrypted: bool,
        is_one_to_one: bool,
        mode: sages_core::FfiRoomNotificationMode,
    },
    AddNotificationKeyword {
        keyword: String,
    },
    RemoveNotificationKeyword {
        keyword: String,
    },
}

pub enum Event {
    #[cfg(feature = "calls")]
    CallStarted {
        attempt: u64,
        result: Result<ActiveCall, String>,
    },
    #[cfg(feature = "calls")]
    CallEnded(u64),
    #[cfg(feature = "calls")]
    CallProgress {
        attempt: u64,
        phase: sages_call::ConnectingPhase,
    },
    MatrixLinkReady {
        link: crate::matrix_links::RoomLink,
        joined: Option<String>,
    },
    SharedIntent(crate::platform::SharedIntent),
    ScheduledFinished(
        Option<SessionGuard>,
        crate::components::scheduled::Operation,
        crate::components::scheduled::Outcome,
    ),
    Verification(Verification),
    Connected {
        user_id: String,
        restored: bool,
    },
    SignInRequired,
    LoginFailed(String),
    BrowserLoginFailed {
        attempt: u64,
        message: String,
    },
    HomeserverProbeStarted(u64),
    HomeserverProbeFinished(u64, Option<HomeserverLoginDetails>),
    RoomsReset(Vec<RoomListEntry>),
    RoomsCached(Vec<RoomListEntry>),
    RoomListFailed(String),
    TimelineDiff {
        revision: u64,
        room_id: String,
        diff: TimelineDiffKind,
    },
    TimelineFailed {
        revision: u64,
        room_id: String,
        message: String,
    },
    ChatPermissionsReady(sages_core::RoomActionState),
    RoomRetention {
        room_id: String,
        max_lifetime_ms: Option<u64>,
    },
    ThreadUnread {
        guard: SessionGuard,
        room_id: String,
        counts: HashMap<String, ThreadUnreadCount>,
    },
    LoggedOut,
    SessionExpired {
        account_id: String,
    },
    ImageLoaded {
        guard: Option<SessionGuard>,
        key: String,
        bytes: Vec<u8>,
        source: Option<ImageSource>,
        raster: Option<(u32, u32, Vec<u8>)>,
    },
    AnimationLoaded {
        guard: SessionGuard,
        key: String,
        animation: Option<DecodedAnimation>,
    },
    ImageFailed {
        guard: Option<SessionGuard>,
        key: String,
        not_found: bool,
    },
    ServerScheduled {
        account: String,
        guard: SessionGuard,
        revision: u64,
        infos: Vec<sages_core::DelayedEventInfo>,
    },
    QrReady(QrMatrix),
    QrScanned,
    QrWaitingForToken {
        user_code: String,
    },
    QrSyncingSecrets,
    QrFailed(String),
    SyncStateChanged(ConnectionState),
    SendingPaused(SessionGuard),
    TotalUnread(u64),
    InvitesBlocked(bool),
    MediaPreviews(sages_core::MediaPreviewMode),
    ImagePacksChanged,
    ScheduledRoomOpened {
        room_id: String,
        name: String,
    },
    RoomActionFailed(String),
    RecentEmojiChanged,
    RedactBatchFinished {
        ok: u64,
        total: u64,
    },
    ParentSpacesReady(std::collections::HashMap<String, Vec<SpaceParentInfo>>),
    RoomHeroesReady(std::collections::HashMap<String, Vec<RoomHeroInfo>>),
    InviterReady {
        room_id: String,
        name: Option<String>,
    },
    InviteActionDone {
        success: bool,
        message: Option<String>,
    },
    AliasCheckResult {
        generation: u64,
        state: AliasCheckState,
    },
    RoomCreated {
        room_id: String,
        added_to_space: bool,
    },
    RoomCreateFailed {
        message: String,
        in_space: bool,
    },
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
    LiveLocationShares {
        room_id: String,
        shares: Vec<sages_core::LiveLocationShareInfo>,
    },
    LiveLocationShareState {
        sharing_rooms: Vec<String>,
    },
    LiveLocationShareError(String),
    LiveLocationStopped,
    StaticLocationShared,
    CurrentLocationReady(Option<(f64, f64)>),
    LinkPreviewReady {
        event_id: String,
        preview: Option<sages_core::LinkPreview>,
    },
    SlashActionMessage(String),
    SlashLeftRoom {
        room_id: String,
    },
    AppWentToBackground(Instant),
    AppWentToForeground(Instant),
    AppCredentialResult {
        request: u64,
        success: bool,
    },
    ThemeChanged,
    NotificationPermissionReady(bool),
    RecordAudioPermissionReady(bool),
    ScreenSecurityChanged(bool),
    PushReceived,
    PushPayload(String, String),
    PushEndpointReceived(String),
    PushCall(SessionGuard, IncomingCall),
    DeclineRinging(String),
    PinnedReady {
        room_id: String,
        ids: Vec<String>,
    },
    PinnedFailed(String),
    PinFailed {
        message: String,
        pinned: bool,
    },
    PinSucceeded {
        pinned: bool,
    },
    FavouriteSet {
        value: bool,
    },
    LowPrioritySet {
        value: bool,
    },
    RoomTagFailed {
        message: String,
        favourite: bool,
    },
    PollEnded,
    AccountFocused {
        account_id: String,
        user_id: String,
        protocol: ProtocolKind,
        capabilities: Option<Capabilities>,
        route: Option<Route>,
        persist_default: bool,
    },
    SdkChatsReady {
        generation: u64,
        chats: Vec<ProtocolChat>,
    },
    SdkMessagesReady {
        generation: u64,
        chat_id: String,
        messages: Vec<ProtocolMessage>,
    },
    SdkFailed(String),
    SdkTimelineFailed {
        generation: u64,
        chat_id: String,
        message: String,
    },
    SdkLoginFailed(String),
    VerificationInboxError(String),
    LocalNetworkGate {
        homeserver: String,
    },
    LocalNetworkPermissionResult(bool),
    MessageEdited {
        is_caption: bool,
    },
    EditFailed {
        message: String,
    },
    SendFailed {
        message: String,
        reply: bool,
    },
    BookmarkToggled {
        added: bool,
    },
    EventDetailsReady {
        key: String,
        event: Option<MessageEvent>,
    },
    AttachmentDownloadProgress {
        key: String,
        sent: u64,
        total: Option<u64>,
    },
    AttachmentDownloaded {
        key: String,
        path: String,
        destination: AttachmentDownload,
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
    BookmarksReady(Vec<Bookmark>),
    BookmarksFailed(String),
    SearchResults {
        query: String,
        generation: u64,
        hits: Vec<sages_core::SearchHit>,
        append: bool,
        next_offset: Option<u32>,
    },
    SearchFailed {
        generation: u64,
        message: String,
    },
    ThreadFailed {
        revision: u64,
        room_id: String,
        root_event_id: String,
        message: String,
    },
    ThreadLiveDiff {
        revision: u64,
        room_id: String,
        root_event_id: String,
        diff: TimelineDiffKind,
    },
    ThreadReadResult {
        guard: SessionGuard,
        room_id: String,
        revision: u64,
        event_id: String,
        timestamp_ms: u64,
        success: bool,
    },
    ThreadSendResult {
        revision: u64,
        account: Option<String>,
        room_id: String,
        thread_root: Option<String>,
        draft: Option<Box<ThreadDraft>>,
        failure: Option<String>,
    },
    RoomInfoReady(sages_core::RoomInfoSnapshot),
    RoomProfileReady {
        room_id: String,
        profile: sages_core::RoomProfile,
    },
    RoomPowerLevelsReady {
        room_id: String,
        levels: sages_core::RoomPowerLevels,
    },
    RoomInfoFailed(String),
    NotificationRulesReady {
        rules: Vec<(String, bool)>,
        defaults: [sages_core::FfiRoomNotificationMode; 4],
        keywords: Vec<String>,
    },
    NotificationRulesFailed(String),
    PushRuleToggleFailed(String),
    NotificationKeywordAddFailed(String),
    ReactionNotificationsReady(bool),
    KeywordChanged {
        keywords: Vec<String>,
    },
    NotificationModeChanged {
        is_encrypted: bool,
        is_one_to_one: bool,
        mode: sages_core::FfiRoomNotificationMode,
    },
    PushRuleToggled {
        rule_id: String,
        enabled: bool,
    },
    WallpaperReady {
        global: Option<WallpaperConfig>,
        rooms: std::collections::HashMap<String, WallpaperConfig>,
    },
    WallpaperFailed(String),
    WallpaperUploadStarted,
    WallpaperUploaded {
        mxc: String,
        room_id: Option<String>,
    },
    SpacesReady(Vec<sages_core::SpaceInfo>),
    SpaceUnreadReady(std::collections::HashMap<String, sages_core::SpaceUnread>),
    SpacesFailed(String),
    SpaceCreated {
        room_id: String,
        name: String,
    },
    SpaceHierarchyReady {
        space_id: String,
        page: sages_core::SpaceHierarchyPage,
        append: bool,
        generation: u64,
    },
    SpaceHierarchyFailed {
        space_id: String,
        generation: u64,
        message: String,
    },
    MediaCacheReady(Vec<sages_core::MediaItem>),
    MediaCacheOverviewReady(sages_core::MediaCacheOverview),
    MediaCacheFailed(String),
    MediaGalleryReady {
        room_id: String,
        events: Vec<sages_core::MessageEvent>,
        limit: usize,
    },
    MediaGalleryFailed(String),
    ForwardComplete {
        results: Vec<ForwardRoomResult>,
    },
    ForwardBatchProgress {
        completed_rooms: usize,
        total_rooms: usize,
        current_message: usize,
        total_messages: usize,
    },
    ForwardRoomStatus(ForwardRoomStatus),
    JoinRoomResult {
        room_id: String,
        ok: bool,
        message: Option<String>,
    },
    PublicRoomsReady(Vec<sages_core::PublicRoom>),
    PublicRoomsFailed(String),
    ReadMarkersChanged {
        room_id: String,
        guard: SessionGuard,
    },
    MarkedReadAt {
        room_id: String,
        guard: SessionGuard,
        event_id: String,
        timestamp_ms: u64,
    },
    AttachmentUploadProgress {
        index: usize,
        total: usize,
        file_name: String,
        sent: u64,
        total_bytes: Option<u64>,
        room_id: String,
        txn_id: String,
    },
    AttachmentUploadFailed {
        message: String,
    },
    AttachmentUploadFinished,
}

#[derive(Clone)]
pub struct AttachmentUi {
    pub selection: uuid::Uuid,
    pub path: crate::platform::PickedFile,
    pub file_name: String,
    pub mime: String,
    pub size_bytes: u64,
    pub preview_key: String,
    pub as_sticker: bool,
}

#[derive(Clone)]
pub enum AttachmentDownload {
    PlayVoice,
    Share {
        mime: String,
        filename: String,
    },
    OpenFile(String),
    #[cfg(not(target_os = "android"))]
    Open,
    #[cfg(not(target_os = "android"))]
    Reveal,
    #[cfg(not(target_os = "android"))]
    Save(PathBuf),
    #[cfg(target_os = "android")]
    Export(String),
}

impl AttachmentDownload {
    pub fn open(attachment: &sages_core::AttachmentInfo) -> Self {
        #[cfg(target_os = "android")]
        return Self::export(attachment);
        #[cfg(not(target_os = "android"))]
        {
            let _ = attachment;
            Self::Open
        }
    }

    pub fn reveal(attachment: &sages_core::AttachmentInfo) -> Self {
        #[cfg(target_os = "android")]
        return Self::export(attachment);
        #[cfg(not(target_os = "android"))]
        {
            let _ = attachment;
            Self::Reveal
        }
    }

    #[cfg(target_os = "android")]
    fn export(attachment: &sages_core::AttachmentInfo) -> Self {
        Self::Export(attachment_save_name(attachment))
    }

    pub fn share(attachment: &sages_core::AttachmentInfo) -> Self {
        Self::Share {
            mime: attachment.mime.clone().unwrap_or_default(),
            filename: attachment_save_name(attachment),
        }
    }
}

pub fn attachment_save_name(attachment: &sages_core::AttachmentInfo) -> String {
    let extension = attachment_extension(attachment);
    let stem = match attachment.kind {
        sages_core::AttachmentKind::Image => "image",
        sages_core::AttachmentKind::Video => "video",
        sages_core::AttachmentKind::Audio => "audio",
        sages_core::AttachmentKind::File => "file",
    };
    match attachment
        .file_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        Some(name) if name.rsplit_once('.').is_some() => name.to_owned(),
        Some(name) => format!("{name}.{extension}"),
        None => format!("{stem}.{extension}"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AttachmentStage {
    Preparing,
    Uploading,
    Sending,
}

/// Global account data event holding saved messages, mirroring the old app so
/// bookmarks follow the account across devices instead of the install.
pub const BOOKMARKS_EVENT_TYPE: &str = "org.mlm.mages.bookmarks";

#[derive(Clone)]
pub struct PushRuleBinding {
    pub kind: sages_core::FfiPushRuleKind,
    pub rule_id: &'static str,
}

pub struct PushRuleToggle {
    pub id: &'static str,
    pub label_key: &'static str,
    pub description_key: &'static str,
    pub rules: &'static [PushRuleBinding],
    pub inverted_semantics: bool,
    pub default_ui_value: bool,
}

const fn bind(kind: sages_core::FfiPushRuleKind, rule_id: &'static str) -> PushRuleBinding {
    PushRuleBinding { kind, rule_id }
}

/// The server-backed notification switches, mirroring the old app's
/// `NotificationToggles` so both clients write the same push rules.
pub const NOTIFICATION_TOGGLES: &[PushRuleToggle] = &[
    PushRuleToggle {
        id: "dm_messages",
        label_key: "messages_in_dms",
        description_key: "direct_messages_from_contacts",
        rules: &[
            bind(
                sages_core::FfiPushRuleKind::Underride,
                ".m.rule.room_one_to_one",
            ),
            bind(
                sages_core::FfiPushRuleKind::Underride,
                ".m.rule.encrypted_room_one_to_one",
            ),
        ],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "group_messages",
        label_key: "messages_in_groups",
        description_key: "messages_in_group_rooms",
        rules: &[
            bind(sages_core::FfiPushRuleKind::Underride, ".m.rule.message"),
            bind(sages_core::FfiPushRuleKind::Underride, ".m.rule.encrypted"),
        ],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "mentions",
        label_key: "mentions",
        description_key: "when_someone_mentions_you_by_name",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Override,
            ".m.rule.is_user_mention",
        )],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "room_mentions",
        label_key: "at_room_mentions",
        description_key: "when_someone_uses_at_room",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Override,
            ".m.rule.is_room_mention",
        )],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "stickers",
        label_key: "stickers",
        description_key: "notify_for_stickers",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Underride,
            "org.mlm.mages.sticker",
        )],
        inverted_semantics: false,
        default_ui_value: false,
    },
    PushRuleToggle {
        id: "live_location",
        label_key: "live_location_notifications",
        description_key: "notify_for_live_location",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Underride,
            "org.mlm.mages.live_location",
        )],
        inverted_semantics: false,
        default_ui_value: false,
    },
    PushRuleToggle {
        id: "invites",
        label_key: "invites",
        description_key: "room_invitations",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Override,
            ".m.rule.invite_for_me",
        )],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "calls",
        label_key: "calls",
        description_key: "incoming_voice_and_video_calls",
        rules: &[bind(sages_core::FfiPushRuleKind::Underride, ".m.rule.call")],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "room_upgrades",
        label_key: "room_upgrades",
        description_key: "when_a_room_is_upgraded_to_a_new_version",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Override,
            ".m.rule.tombstone",
        )],
        inverted_semantics: false,
        default_ui_value: true,
    },
    PushRuleToggle {
        id: "bot_notices",
        label_key: "bot_messages",
        description_key: "messages_from_bots_and_bridges",
        rules: &[bind(
            sages_core::FfiPushRuleKind::Override,
            ".m.rule.suppress_notices",
        )],
        inverted_semantics: true,
        default_ui_value: false,
    },
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bookmark {
    #[serde(rename = "roomId")]
    pub room_id: String,
    #[serde(rename = "roomName")]
    pub room_name: String,
    #[serde(rename = "eventId")]
    pub event_id: String,
    #[serde(default)]
    pub sender: Option<String>,
    #[serde(default)]
    pub preview: String,
    #[serde(rename = "timestampMs")]
    pub timestamp_ms: u64,
    #[serde(rename = "addedAtMs")]
    pub added_at_ms: u64,
}

#[derive(Clone, Debug)]
pub struct PushHistoryEntry {
    pub id: u64,
    pub timestamp_ms: u64,
    pub platform: String,
    pub raw: String,
    pub summary: String,
}

pub fn split_notification_tag(tag: &str) -> Option<crate::notification_key::NotificationKey> {
    crate::notification_key::NotificationKey::parse_tag(tag)
}

pub fn auto_download_network() -> (bool, bool) {
    match crate::platform::network_kind() {
        "Roaming" => (true, true),
        "Mobile" | "Mobile data" => (true, false),
        _ => (false, false),
    }
}

fn auto_download_networks(values: &[String]) -> Vec<sages_core::AutoDownloadNetwork> {
    values
        .iter()
        .filter_map(|value| match value.as_str() {
            "Wi-Fi" => Some(sages_core::AutoDownloadNetwork::Wifi),
            "Mobile data" => Some(sages_core::AutoDownloadNetwork::Mobile),
            "Roaming" => Some(sages_core::AutoDownloadNetwork::Roaming),
            _ => None,
        })
        .collect()
}

pub fn auto_download_rules(settings: &Settings) -> sages_core::MediaAutoDownloadRules {
    sages_core::MediaAutoDownloadRules {
        photos: auto_download_networks(&settings.auto_download_photos),
        audio: auto_download_networks(&settings.auto_download_audio),
        video: auto_download_networks(&settings.auto_download_video),
        documents: auto_download_networks(&settings.auto_download_documents),
    }
}

#[derive(Serialize, Deserialize, Default)]
struct BookmarksContent {
    #[serde(default)]
    bookmarks: Vec<Bookmark>,
}

pub const WALLPAPER_EVENT_TYPE: &str = "org.mlm.mages.wallpaper";
pub const WALLPAPER_ROOMS_EVENT_TYPE: &str = "org.mlm.mages.wallpaper.rooms";

/// Serialises wallpaper read-modify-write cycles: concurrent commands would
/// otherwise overwrite each other's account-data updates.
static WALLPAPER_WRITE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub const WALLPAPER_DEFAULT_OPACITY: f32 = 0.35;
pub const WALLPAPER_MIN_OPACITY: f32 = 0.05;
pub const WALLPAPER_MAX_OPACITY: f32 = 1.0;
pub const WALLPAPER_MIN_BLUR: f32 = 0.0;
pub const WALLPAPER_MAX_BLUR: f32 = 25.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WallpaperConfig {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "default_wallpaper_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub blur: f32,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            url: None,
            opacity: WALLPAPER_DEFAULT_OPACITY,
            blur: 0.0,
        }
    }
}

fn default_wallpaper_opacity() -> f32 {
    WALLPAPER_DEFAULT_OPACITY
}

impl WallpaperConfig {
    pub fn clamped(&self) -> Self {
        Self {
            url: self.url.clone(),
            opacity: self
                .opacity
                .clamp(WALLPAPER_MIN_OPACITY, WALLPAPER_MAX_OPACITY),
            blur: self.blur.clamp(WALLPAPER_MIN_BLUR, WALLPAPER_MAX_BLUR),
        }
    }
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

#[derive(Clone)]
pub struct Verification {
    pub user: String,
    pub device: Option<String>,
    pub flow: String,
    pub phase: Option<sages_core::VerifEvent>,
    pub incoming: bool,
}

struct VerificationInbox(EventSender, SessionGuard);
impl sages_core::VerificationInboxObserver for VerificationInbox {
    fn on_request(&self, flow: String, user: String, device: String) {
        if self.1.is_current() {
            let _ = self.0.send(Event::Verification(Verification {
                user,
                device: Some(device),
                flow,
                phase: None,
                incoming: true,
            }));
        }
    }
    fn on_error(&self, message: String) {
        if self.1.is_current() {
            let _ = self.0.send(Event::VerificationInboxError(message));
        }
    }
}

#[cfg(not(feature = "calls"))]
#[derive(Clone)]
pub struct CallSession {
    #[allow(dead_code)]
    attempt: u64,
}

#[cfg(not(feature = "calls"))]
pub struct ActiveCall;

#[cfg(feature = "calls")]
#[derive(Clone)]
pub struct CallSession {
    pub active: Arc<ActiveCall>,
    attempt: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPhase {
    Preparing,
    LoadingRoom,
    OpeningSlot,
    Joining,
}

#[cfg(feature = "calls")]
impl From<sages_call::ConnectingPhase> for CallPhase {
    fn from(phase: sages_call::ConnectingPhase) -> Self {
        match phase {
            sages_call::ConnectingPhase::Preparing => Self::Preparing,
            sages_call::ConnectingPhase::LoadingRoom => Self::LoadingRoom,
            sages_call::ConnectingPhase::OpeningSlot => Self::OpeningSlot,
            sages_call::ConnectingPhase::Joining => Self::Joining,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CallConnectingState {
    Progress(CallPhase),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallConnecting {
    pub title: String,
    pub room_id: String,
    pub intent: sages_core::ElementCallIntent,
    pub state: CallConnectingState,
}

#[cfg(feature = "calls")]
pub struct ActiveCall {
    pub handle: sages_call::CallHandle,
    pub room_id: String,
    pub room_name: String,
    pub voice_only: bool,
    runtime: tokio::runtime::Handle,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub share: Option<crate::desktop_share::DesktopShare>,
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    capture: Option<crate::call_capture::CallCapture>,
    #[cfg(target_os = "android")]
    capture: Option<crate::platform::call_media::CaptureLease>,
    output: Arc<crate::call_capture::CpalAudioSink>,
}

#[cfg(feature = "calls")]
impl ActiveCall {
    pub fn audio_output(&self) -> sages_call_repose::AudioOutputControls {
        let list = self.output.clone();
        let select = self.output.clone();
        sages_call_repose::AudioOutputControls {
            list: Rc::new(move || list.outputs()),
            select: Rc::new(move |id| select.select_output(id)),
        }
    }

    #[cfg(target_os = "android")]
    pub fn set_media(&self, source: sages_call_repose::CallMedia, enabled: bool) {
        crate::platform::call_media::set_media(source, enabled);
    }

    #[cfg(not(target_os = "android"))]
    pub fn set_media(&self, source: sages_call_repose::CallMedia, enabled: bool) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(capture) = &self.capture {
            capture.set_media(source, enabled);
        }
        let handle = self.handle.clone();
        self.runtime.spawn(async move {
            let result = match source {
                sages_call_repose::CallMedia::Microphone => {
                    handle.set_microphone_enabled(enabled).await
                }
                sages_call_repose::CallMedia::Camera => handle.set_camera_enabled(enabled).await,
                sages_call_repose::CallMedia::ScreenShare => return,
            };
            if let Err(error) = result {
                log::warn!("call media control failed: {error}");
            }
        });
    }

    pub fn preview(&self) -> Option<std::rc::Rc<sages_call::FrameSlot>> {
        #[cfg(target_os = "android")]
        {
            return self
                .capture
                .as_ref()
                .map(|capture| std::rc::Rc::new(capture.preview()));
        }
        #[cfg(all(not(target_os = "android"), not(target_family = "wasm")))]
        {
            return self
                .capture
                .as_ref()
                .map(|capture| std::rc::Rc::new(capture.slot()));
        }
        #[cfg(target_family = "wasm")]
        {
            None
        }
    }
}

#[cfg(feature = "calls")]
impl Drop for ActiveCall {
    fn drop(&mut self) {
        #[cfg(all(not(target_os = "android"), not(target_family = "wasm")))]
        if let Some(capture) = &self.capture {
            capture.stop();
        }
        #[cfg(target_os = "android")]
        self.capture.take();
        self.output.stop();
        let handle = self.handle.clone();
        self.runtime.spawn(async move { handle.shutdown().await });
    }
}

#[derive(Clone)]
pub struct ForwardAttachment {
    pub path: crate::platform::PickedFile,
    pub mime: String,
    pub file_name: String,
}

#[derive(Clone)]
pub struct ForwardRoomResult {
    pub room_id: String,
    pub successful: usize,
    pub attempted: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ForwardStage {
    Sending,
    Success,
    PartialSuccess,
    Failed,
}

#[derive(Clone)]
pub struct ForwardRoomStatus {
    pub room_id: String,
    pub stage: ForwardStage,
    pub current_message: usize,
    pub total_messages: usize,
    pub successful_messages: usize,
    pub error_message: Option<String>,
}

#[derive(Clone)]
pub struct ForwardBatchProgress {
    pub completed_rooms: usize,
    pub total_rooms: usize,
    pub current_message: usize,
    pub total_messages: usize,
}

pub struct Store {
    pub forward_batch_progress: Signal<Option<ForwardBatchProgress>>,
    pub forward_room_statuses: Signal<std::collections::HashMap<String, ForwardRoomStatus>>,
    pub forward_submitting: Signal<bool>,
    pub verification: Signal<Option<Verification>>,
    pub call: Signal<Option<CallSession>>,
    call_attempt: std::cell::Cell<u64>,
    pub call_connecting: Signal<Option<CallConnecting>>,
    pub commands: Sender<Command>,
    pub(crate) ui_events: EventSender,
    pub events: Receiver<Event>,
    pub nav: Signal<Vec<Route>>,
    account_ui: RefCell<HashMap<String, AccountUiSnapshot>>,
    /// True while a saved session is being restored at cold start; the root
    /// shows the splash gate instead of the login (Connect) route.
    pub booting: Signal<bool>,
    pub settings: Signal<Settings>,
    pub homeserver: Signal<String>,
    pub username: Signal<String>,
    pub password: Signal<String>,
    pub busy: Signal<bool>,
    pub status: Signal<Option<String>>,
    browser_login_cancel: std::cell::RefCell<Option<oneshot::Sender<()>>>,
    browser_login_generation: Arc<AtomicU64>,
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
    pub sdk_generation: Arc<AtomicU64>,
    pub sdk_capabilities: Signal<Capabilities>,
    pub sdk_login_pending: Signal<bool>,
    pub sdk_login_error: Signal<Option<String>>,
    pub rooms: Signal<Rc<Vec<RoomListEntry>>>,
    pub rooms_loading: Signal<bool>,
    pub parent_spaces: Signal<Rc<std::collections::HashMap<String, Vec<SpaceParentInfo>>>>,
    pub room_heroes: Signal<std::collections::HashMap<String, Vec<RoomHeroInfo>>>,
    meta_key: std::cell::RefCell<String>,
    pub room_search: Signal<String>,
    pub unread_only: Signal<bool>,
    pub type_filter: Signal<RoomTypeFilter>,
    pub selection_mode: Signal<bool>,
    pub selected_rooms: Signal<Vec<String>>,
    pub offline_banner: Signal<Option<ConnectionState>>,
    pub connection_state: Signal<Option<ConnectionState>>,
    pub offline_banner_debouncer: repose_core::timer::Debouncer,

    pub room_actions_sheet: Signal<Option<(String, String)>>,
    pub decline_invite: Signal<Option<DeclineInviteUi>>,
    pub show_leave_confirm: Signal<bool>,
    pub start_chat_open: Signal<bool>,
    pub account_switcher_open: Signal<bool>,
    pub expired_account: Signal<Option<String>>,
    pub local_network_gate: Signal<Option<String>>,
    pub local_network_asked: Signal<bool>,
    pub create_room_open: Signal<bool>,
    pub alias_check: Signal<AliasCheckState>,
    pub create_room_error: Signal<Option<String>>,
    pub create_room_busy: Signal<bool>,
    alias_generation: Arc<AtomicU64>,
    pub messages: Signal<Rc<Vec<MessageEvent>>>,
    pub active_room: Signal<Option<String>>,
    pub active_room_profile: Signal<Option<sages_core::RoomProfile>>,
    pub active_room_power_levels: Signal<Option<Rc<sages_core::RoomPowerLevels>>>,
    pub active_room_name: Signal<String>,
    pub unread_retention_epoch: Signal<u64>,
    pub message_text: Signal<String>,
    pub share_text: Signal<String>,
    pub share_query: Signal<String>,
    pub share_selected_ids: Signal<Vec<String>>,
    room_drafts: RefCell<HashMap<String, String>>,
    draft_save: repose_core::timer::Debouncer,
    composer_backup: RefCell<String>,
    pub scheduled_edit: Signal<Option<crate::components::scheduled::Entry>>,
    pub schedule_action: Signal<Option<crate::components::scheduled::PendingAction>>,
    pub scheduled_pending: Signal<std::collections::HashSet<String>>,
    pub scheduled_server: Signal<Vec<crate::components::scheduled::Entry>>,
    pub scheduled_revision: std::cell::Cell<u64>,
    pub total_unread: Signal<u64>,
    pub unread_total: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub typing_users: Signal<Vec<String>>,
    pub live_location: Signal<Vec<sages_core::LiveLocationShareInfo>>,
    pub live_sharing_rooms: Signal<Vec<String>>,
    pub live_sharing_error: Signal<Option<String>>,
    pub live_location_sheet_open: Signal<bool>,
    pub live_location_busy: Signal<bool>,
    pub location_picker_open: Signal<bool>,
    pub location_viewer: Signal<Option<LocationViewer>>,
    pub link_previews: Signal<std::collections::HashMap<String, Option<sages_core::LinkPreview>>>,
    pub link_preview_inflight: Signal<std::collections::HashSet<String>>,
    pub expanded_message_id: Signal<Option<String>>,
    pub avatar_viewer: Signal<Option<(String, String)>>,
    pub app_locked: Signal<bool>,
    pub app_in_background: Signal<bool>,
    pub window_focused: Signal<bool>,
    pub app_lock_episode: Signal<u64>,
    credential_id: std::cell::Cell<u64>,
    pub credential_request: Signal<Option<CredentialPurpose>>,
    unlock_on_resume: std::cell::Cell<bool>,
    pub record_audio_permission_seq: Signal<u64>,
    pub voice_uploads: RefCell<Vec<crate::components::voice_recorder::Upload>>,
    pub incoming_calls: Signal<Vec<IncomingCall>>,
    app_backgrounded_at: std::cell::Cell<Option<Instant>>,
    pub location_picker_sending: Signal<bool>,
    pub picker_initial: Signal<Option<(f64, f64)>>,
    pub picker_centering: Signal<bool>,
    pub picker_center_seq: Signal<u64>,
    pub reply_to: Signal<Option<MessageEvent>>,
    pub editing: Signal<Option<MessageEvent>>,
    pub message_actions: Signal<Option<MessageEvent>>,
    pub message_info: Signal<Option<MessageEvent>>,
    pub room_member_target: Signal<Option<crate::components::message_sheets::RoomMemberTarget>>,
    pub poll_editor: Signal<Option<crate::components::poll::PollEditor>>,
    pub timeline_loading: Signal<bool>,
    pub chat_permissions: Signal<Option<sages_core::RoomActionState>>,
    pub room_retention: Signal<Option<u64>>,
    pub timeline_error: Signal<Option<String>>,
    pub revealed_media: Signal<std::collections::HashSet<String>>,
    pub thread_root_id: Signal<Option<String>>,
    pub thread_room_id: Signal<Option<String>>,
    pub thread_messages: Signal<Rc<Vec<MessageEvent>>>,
    pub thread_live_messages: Signal<Rc<Vec<MessageEvent>>>,
    pub thread_loading: Signal<bool>,
    pub thread_error: Signal<Option<String>>,
    pub thread_has_more: Signal<bool>,
    pub thread_page: crate::request::HistoryRequest,
    pub thread_root_details: crate::request::Request<Option<MessageEvent>>,
    thread_read: RefCell<Option<(String, u64)>>,
    thread_marking: RefCell<Option<String>>,
    pub thread_revision: std::cell::Cell<u64>,
    pub room_info: Signal<Option<sages_core::RoomInfoSnapshot>>,
    pub room_info_loading: Signal<bool>,
    pub notification_rules: Signal<Vec<(String, String, bool)>>,
    pub reaction_notifications: Signal<bool>,
    pub notification_defaults: Signal<[sages_core::FfiRoomNotificationMode; 4]>,
    pub notification_keywords: Signal<Vec<String>>,
    pub notification_rules_loading: Signal<bool>,
    pub notification_keyword_add_failed: Signal<bool>,
    pub wallpaper: Signal<Option<WallpaperConfig>>,
    pub room_wallpapers: Signal<std::collections::HashMap<String, WallpaperConfig>>,
    pub wallpaper_loading: Signal<bool>,
    pub wallpaper_uploading: Signal<bool>,
    pub spaces: Signal<Vec<sages_core::SpaceInfo>>,
    pub spaces_loading: Signal<bool>,
    pub space_unread: Signal<std::collections::HashMap<String, sages_core::SpaceUnread>>,
    pub space_children: Signal<Vec<sages_core::SpaceChildInfo>>,
    pub space_hierarchy_loading: Signal<bool>,
    pub space_hierarchy_next: Signal<Option<String>>,
    pub space_hierarchy_generation: std::cell::Cell<u64>,
    pub media_items: Signal<Vec<sages_core::MediaItem>>,
    pub media_overview: Signal<Option<sages_core::MediaCacheOverview>>,
    pub media_cache_loading: Signal<bool>,
    pub media_gallery_events: Signal<Rc<Vec<sages_core::MessageEvent>>>,
    pub media_gallery_loading: Signal<bool>,
    pub media_gallery_has_more: Signal<bool>,
    pub viewer_event_id: Signal<Option<String>>,
    pub sticker_picker_open: Signal<bool>,
    pub public_rooms: Signal<Vec<sages_core::PublicRoom>>,
    pub public_rooms_loading: Signal<bool>,
    pub join_room_input: Signal<String>,
    pub read_receipts: Signal<Option<ReadReceiptsUi>>,
    pub pinned_ids: Signal<Vec<String>>,
    pub thread_unread: Signal<std::collections::HashMap<String, ThreadUnreadCount>>,
    pub last_read: Signal<Option<OwnReceipt>>,
    pub room_revision: std::cell::Cell<u64>,
    pub(crate) room_timeline: RefCell<Rc<crate::screens::timeline::RoomTimelineState>>,
    read_request: crate::request::Request<(OwnReceipt, Option<String>)>,
    local_reads: RefCell<HashMap<String, OwnReceipt>>,
    pending_receipt: RefCell<Option<(OwnReceipt, Option<String>)>>,
    pub message_selection: Signal<bool>,
    pub selected_messages: Signal<Vec<String>>,
    pub pinned_open: Signal<bool>,
    pub pinned_details: Signal<std::collections::HashMap<String, Option<MessageEvent>>>,
    pub report_target: Signal<Option<MessageEvent>>,
    pub voice_playing: Signal<Option<String>>,
    pub voice_position: Signal<u64>,
    pub voice_speeds: Signal<std::collections::HashMap<String, f32>>,
    pub attachments: Signal<Vec<AttachmentUi>>,
    pub attachment_busy: Signal<Option<String>>,
    pub attachment_txn: Signal<Option<(String, String)>>,
    pub pack_revision: Signal<u64>,
    pub recent_emoji_revision: Signal<u64>,
    pub(crate) pack_updates: crate::components::sticker_picker::PackUpdates,
    pack_room: RefCell<Option<String>>,
    room_packs: crate::request::Request<Vec<ImagePackSummary>>,
    pub bookmarks: Signal<Vec<Bookmark>>,
    pub bookmarks_loading: Signal<bool>,
    pub search_query: Signal<String>,
    pub search_results: Signal<Vec<sages_core::SearchHit>>,
    pub search_loading: Signal<bool>,
    pub search_appending: Signal<bool>,
    pub search_error: Signal<Option<String>>,
    pub search_scoped_room: Signal<Option<String>>,
    pub room_search_open: Signal<bool>,
    pub search_history: Signal<Vec<String>>,
    pub push_history: Signal<Vec<PushHistoryEntry>>,
    pub push_rules_revision: Signal<u64>,
    pub search_next_offset: Signal<Option<u32>>,
    pub search_generation: AtomicU64,
    pub attachment_progress: Signal<f32>,
    pub attachment_downloads: Signal<std::collections::HashMap<String, Option<f32>>>,
    pub attachment_stage: Signal<AttachmentStage>,
    voice_pending: std::cell::RefCell<Option<String>>,
    seen_by_fetched: std::cell::RefCell<std::collections::HashSet<String>>,
    pub data_dir: PathBuf,
    render_cx: std::cell::OnceCell<RenderContext>,
    images: RefCell<HashMap<String, CachedImage>>,
    image_access: std::cell::Cell<u64>,
    images_version: Signal<u64>,
    animations: RefCell<HashMap<String, Rc<AnimatedImage>>>,
    image_gate: RequestGate,
    pub notifications: Arc<crate::notifications::Notifications>,
    probe_generation: Arc<AtomicU64>,
    thread_snapshot_cache: RefCell<
        Option<(
            Rc<Vec<MessageEvent>>,
            Rc<Vec<MessageEvent>>,
            Rc<Vec<MessageEvent>>,
        )>,
    >,
}

pub fn thread_draft_key(room_id: &str, root_event_id: &str) -> String {
    format!("thread:{room_id}\u{1f}{root_event_id}")
}

fn account_draft_key(account: &str, room: &str) -> String {
    format!("account:{account}\u{1f}{room}")
}

pub fn thread_read_key(account: &str, room: &str, root: &str) -> String {
    format!("{account}\u{1f}{room}\u{1f}{root}")
}

#[derive(Clone)]
pub struct ImageSource {
    mxc: String,
    max_px: u32,
    encrypted: Option<sages_core::EncFile>,
    as_file: bool,
}

struct CachedImage {
    image: repose_core::ImageHandleGuard,
    last_used: u64,
    source: Option<ImageSource>,
    animation_bytes: u64,
}

struct AnimatedFrame {
    rgba: Vec<u8>,
    delay_ms: u32,
}

struct AnimatedImage {
    image: repose_core::ImageHandleGuard,
    width: u32,
    height: u32,
    frames: Vec<AnimatedFrame>,
    started: std::cell::Cell<Instant>,
    index: std::cell::Cell<usize>,
    playing: RefCell<std::rc::Weak<std::cell::Cell<bool>>>,
    timer: RefCell<Option<repose_core::timer::TimerHandle>>,
    bytes: u64,
}

fn animation_bytes(animations: &HashMap<String, Rc<AnimatedImage>>) -> u64 {
    animations.values().map(|animation| animation.bytes).sum()
}

fn loaded_media(
    guard: SessionGuard,
    key: String,
    source: ImageSource,
    bytes: Vec<u8>,
    animate: bool,
) -> Event {
    match sretch::loader::decode(&bytes, source.max_px, animate) {
        Decoded::Animation(animation) => Event::AnimationLoaded {
            guard,
            key,
            animation,
        },
        Decoded::Still {
            bytes,
            raster,
            animated,
        } => Event::ImageLoaded {
            guard: Some(guard),
            key,
            bytes,
            source: animated.then_some(source),
            raster,
        },
    }
}

impl AnimatedImage {
    fn tick(self: &Rc<Self>, render: RenderContext, playing: std::rc::Weak<std::cell::Cell<bool>>) {
        if !self.playing.borrow().ptr_eq(&playing) {
            return;
        }
        let active = playing.strong_count() != 0;
        let total: u64 = self
            .frames
            .iter()
            .map(|frame| u64::from(frame.delay_ms))
            .sum();
        let mut elapsed = if active {
            self.started.get().elapsed().as_millis() as u64 % total.max(1)
        } else {
            0
        };
        for (index, frame) in self.frames.iter().enumerate() {
            let duration = u64::from(frame.delay_ms);
            if elapsed >= duration {
                elapsed -= duration;
                continue;
            }
            if self.index.replace(index) != index {
                render.set_image_rgba8(
                    self.image.handle,
                    self.width,
                    self.height,
                    frame.rgba.clone(),
                    true,
                );
            }
            if active {
                let weak = Rc::downgrade(self);
                let timer = repose_core::timer::delay(
                    Duration::from_millis(duration - elapsed),
                    move || {
                        if let Some(animation) = weak.upgrade() {
                            animation.tick(render, playing);
                        }
                    },
                );
                self.timer.replace(Some(timer));
            }
            break;
        }
    }
}

pub fn base_store_dir() -> PathBuf {
    crate::platform::data_dir()
}

thread_local! {
    static ACTIVE_STORE: RefCell<Option<std::rc::Weak<Store>>> = const { RefCell::new(None) };
}

pub(crate) fn register_active_store(store: &Rc<Store>) {
    ACTIVE_STORE.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(store)));
}

pub(crate) fn flush_persisted_state() {
    let store = ACTIVE_STORE.with(|slot| slot.borrow().as_ref().and_then(std::rc::Weak::upgrade));
    if let Some(store) = store {
        store.persist_room_drafts();
        crate::settings_file::save_settings(&store.settings.get());
    }
}

impl Store {
    pub fn new() -> Rc<Self> {
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
        let (evt_tx, evt_rx) = crossbeam_channel::unbounded();
        let data_dir = base_store_dir();
        let settings = crate::settings_file::load_settings();
        let probe_generation = Arc::new(AtomicU64::new(0));
        let sdk_generation = Arc::new(AtomicU64::new(0));
        let notifications = Arc::new(crate::notifications::Notifications::default());
        let unread_total = Arc::new(AtomicU64::new(0));
        spawn_background(
            notifications.clone(),
            unread_total.clone(),
            cmd_rx,
            EventSender(evt_tx.clone()),
            probe_generation.clone(),
            cmd_tx.clone(),
            sdk_generation.clone(),
        );

        #[cfg(target_os = "android")]
        {
            let theme_tx = cmd_tx.clone();
            rlobkit_app_events::theme::set_on_theme(move |_| {
                let _ = theme_tx.send(Command::ThemeChanged);
            });
        }
        {
            let push_tx = cmd_tx.clone();
            let payload_tx = cmd_tx.clone();
            let endpoint_tx = cmd_tx.clone();
            crate::platform::set_push_listeners(
                move || {
                    let _ = push_tx.send(Command::PushReceived);
                },
                move |raw| {
                    let _ = payload_tx.send(Command::PushPayload(raw));
                },
                move |endpoint| {
                    let _ = endpoint_tx.send(Command::PushEndpointReceived(endpoint));
                },
            );
        }
        let _ = cmd_tx.send(Command::SetScreenSecurity(settings.screen_security_enabled));
        let _ = cmd_tx.send(Command::SetLiveLocationMinDistance(
            settings.live_location_min_distance_meters,
        ));
        let accounts_file = accounts::load_accounts(&data_dir);
        let drafts = serde_json::from_str::<HashMap<String, String>>(&settings.room_drafts_json)
            .unwrap_or_default()
            .into_iter()
            .map(|(key, text)| {
                if !key.starts_with("account:")
                    && let Some(account) = &accounts_file.active_id
                {
                    (account_draft_key(account, &key), text)
                } else {
                    (key, text)
                }
            })
            .collect();
        let booting = saved_session_present(&data_dir, &accounts_file);
        let locked = cfg!(target_os = "android") && settings.app_lock_enabled;
        let seeded_search_history: Vec<String> =
            serde_json::from_str(&settings.search_history_json).unwrap_or_default();
        Rc::new(Self {
            forward_batch_progress: signal(None),
            forward_room_statuses: signal(std::collections::HashMap::new()),
            forward_submitting: signal(false),
            verification: signal(None),
            call: signal(None),
            call_attempt: std::cell::Cell::new(0),
            call_connecting: signal(None),
            commands: cmd_tx,
            ui_events: EventSender(evt_tx),
            events: evt_rx,
            nav: signal(Vec::new()),
            account_ui: RefCell::new(HashMap::new()),
            booting: signal(booting),
            settings: signal(settings.clone()),
            homeserver: signal(restore_default_homeserver(&accounts_file)),
            username: signal(String::new()),
            password: signal(String::new()),
            busy: signal(false),
            status: signal(None),
            browser_login_cancel: Default::default(),
            browser_login_generation: Default::default(),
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
            sdk_generation,
            sdk_capabilities: signal(Capabilities::default()),
            sdk_login_pending: signal(false),
            sdk_login_error: signal(None),
            rooms: signal(Rc::new(Vec::new())),
            rooms_loading: signal(true),
            parent_spaces: signal(Rc::new(std::collections::HashMap::new())),
            room_heroes: signal(std::collections::HashMap::new()),
            meta_key: std::cell::RefCell::new(String::new()),
            room_search: signal(String::new()),
            unread_only: signal(false),
            type_filter: signal(RoomTypeFilter::All),
            selection_mode: signal(false),
            selected_rooms: signal(Vec::new()),
            offline_banner: signal(None),
            connection_state: signal(None),
            offline_banner_debouncer: repose_core::timer::Debouncer::new(Duration::from_millis(
                1000,
            )),

            room_actions_sheet: signal(None),
            decline_invite: signal(None),
            show_leave_confirm: signal(false),
            start_chat_open: signal(false),
            account_switcher_open: signal(false),
            expired_account: signal(None),
            local_network_gate: signal(None),
            local_network_asked: signal(false),
            create_room_open: signal(false),
            alias_check: signal(AliasCheckState::Unknown),
            create_room_error: signal(None),
            create_room_busy: signal(false),
            alias_generation: Arc::new(AtomicU64::new(0)),
            messages: signal(Rc::new(Vec::new())),
            active_room: signal(None),
            active_room_profile: signal(None),
            active_room_power_levels: signal(None),
            active_room_name: signal(String::new()),
            unread_retention_epoch: signal(0),
            message_text: signal(String::new()),
            share_text: signal(String::new()),
            share_query: signal(String::new()),
            share_selected_ids: signal(Vec::new()),
            room_drafts: RefCell::new(drafts),
            draft_save: repose_core::timer::Debouncer::new(Duration::from_secs(1)),
            composer_backup: RefCell::new(String::new()),
            scheduled_edit: signal(None),
            schedule_action: signal(None),
            scheduled_pending: signal(std::collections::HashSet::new()),
            scheduled_server: signal(Vec::new()),
            scheduled_revision: std::cell::Cell::new(0),
            total_unread: signal(0),
            unread_total: unread_total.clone(),
            typing_users: signal(Vec::new()),
            live_location: signal(Vec::new()),
            live_sharing_rooms: signal(Vec::new()),
            live_sharing_error: signal(None),
            live_location_sheet_open: signal(false),
            live_location_busy: signal(false),
            location_picker_open: signal(false),
            location_viewer: signal(None),
            link_previews: signal(std::collections::HashMap::new()),
            link_preview_inflight: signal(std::collections::HashSet::new()),
            expanded_message_id: signal(None),
            avatar_viewer: signal(None),
            app_locked: signal(locked),
            app_in_background: signal(false),
            window_focused: signal(false),
            app_lock_episode: signal(u64::from(locked)),
            credential_id: std::cell::Cell::new(0),
            credential_request: signal(None),
            unlock_on_resume: std::cell::Cell::new(false),
            record_audio_permission_seq: signal(0),
            voice_uploads: Default::default(),
            incoming_calls: signal(Vec::new()),
            app_backgrounded_at: std::cell::Cell::new(None),
            location_picker_sending: signal(false),
            picker_initial: signal(None),
            picker_centering: signal(false),
            picker_center_seq: signal(0),
            reply_to: signal(None),
            editing: signal(None),
            message_actions: signal(None),
            message_info: signal(None),
            room_member_target: signal(None),
            poll_editor: signal(None),
            timeline_loading: signal(false),
            chat_permissions: signal(None),
            room_retention: signal(None),
            timeline_error: signal(None),
            revealed_media: signal(Default::default()),
            thread_root_id: signal(None),
            thread_room_id: signal(None),
            thread_messages: signal(Rc::new(Vec::new())),
            thread_live_messages: signal(Rc::new(Vec::new())),
            thread_loading: signal(false),
            thread_error: signal(None),
            thread_has_more: signal(true),
            thread_page: Default::default(),
            thread_root_details: Default::default(),
            thread_read: RefCell::new(None),
            thread_marking: RefCell::new(None),
            thread_revision: std::cell::Cell::new(0),
            room_info: signal(None),
            room_info_loading: signal(false),
            notification_rules: signal(Vec::new()),
            reaction_notifications: signal(false),
            notification_defaults: signal([
                sages_core::FfiRoomNotificationMode::AllMessages,
                sages_core::FfiRoomNotificationMode::AllMessages,
                sages_core::FfiRoomNotificationMode::AllMessages,
                sages_core::FfiRoomNotificationMode::AllMessages,
            ]),
            notification_keywords: signal(Vec::new()),
            notification_rules_loading: signal(false),
            notification_keyword_add_failed: signal(false),
            wallpaper: signal(None),
            room_wallpapers: signal(std::collections::HashMap::new()),
            wallpaper_loading: signal(false),
            wallpaper_uploading: signal(false),
            spaces: signal(Vec::new()),
            spaces_loading: signal(false),
            space_unread: signal(std::collections::HashMap::new()),
            space_children: signal(Vec::new()),
            space_hierarchy_loading: signal(false),
            space_hierarchy_next: signal(None),
            space_hierarchy_generation: std::cell::Cell::new(0),
            media_items: signal(Vec::new()),
            media_overview: signal(None),
            media_cache_loading: signal(false),
            media_gallery_events: signal(Rc::new(Vec::new())),
            media_gallery_loading: signal(false),
            media_gallery_has_more: signal(false),
            viewer_event_id: signal(None),
            sticker_picker_open: signal(false),
            public_rooms: signal(Vec::new()),
            public_rooms_loading: signal(false),
            join_room_input: signal(String::new()),
            read_receipts: signal(None),
            pinned_ids: signal(Vec::new()),
            thread_unread: signal(std::collections::HashMap::new()),
            last_read: signal(None),
            room_revision: Default::default(),
            room_timeline: Default::default(),
            read_request: Default::default(),
            local_reads: RefCell::new(HashMap::new()),
            pending_receipt: RefCell::new(None),
            message_selection: signal(false),
            selected_messages: signal(Vec::new()),
            pinned_open: signal(false),
            pinned_details: signal(std::collections::HashMap::new()),
            report_target: signal(None),
            voice_playing: signal(None),
            voice_position: signal(0),
            voice_speeds: signal(std::collections::HashMap::new()),
            attachments: signal(Vec::new()),
            attachment_busy: signal(None),
            attachment_txn: signal(None),
            pack_revision: signal(0),
            recent_emoji_revision: signal(0),
            pack_updates: Default::default(),
            pack_room: RefCell::new(None),
            room_packs: Default::default(),
            bookmarks: signal(Vec::new()),
            bookmarks_loading: signal(false),
            search_query: signal(String::new()),
            search_results: signal(Vec::new()),
            search_loading: signal(false),
            search_appending: signal(false),
            search_error: signal(None),
            search_scoped_room: signal(None),
            room_search_open: signal(false),
            search_history: signal(seeded_search_history),
            push_history: signal(Vec::new()),
            push_rules_revision: signal(0),
            search_next_offset: signal(None),
            search_generation: AtomicU64::new(0),
            attachment_progress: signal(0.0),
            attachment_downloads: signal(std::collections::HashMap::new()),
            attachment_stage: signal(AttachmentStage::Preparing),
            voice_pending: std::cell::RefCell::new(None),
            seen_by_fetched: std::cell::RefCell::new(std::collections::HashSet::new()),
            data_dir,
            render_cx: std::cell::OnceCell::new(),
            images: std::cell::RefCell::new(std::collections::HashMap::new()),
            image_access: std::cell::Cell::new(0),
            thread_snapshot_cache: RefCell::new(None),
            images_version: signal(0),
            animations: RefCell::new(HashMap::new()),
            image_gate: RequestGate::new(),
            notifications,
            probe_generation,
        })
    }

    pub fn create_image_preview(&self, bytes: &[u8]) -> Option<repose_core::ImageHandleGuard> {
        let render = self.render_cx.get()?;
        let image = repose_core::ImageHandleGuard::new(render);
        render.set_image_encoded(image.handle, bytes.to_vec(), true);
        Some(image)
    }

    pub fn set_render_cx(&self, cx: RenderContext) {
        let _ = self.render_cx.set(cx);
    }

    pub fn render_context(&self) -> Option<RenderContext> {
        self.render_cx.get().cloned()
    }

    #[cfg(feature = "calls")]
    pub fn start_call(&self) {
        self.start_call_with(sages_core::ElementCallIntent::StartCall);
    }

    #[cfg(feature = "calls")]
    pub fn start_voice_call(&self) {
        self.start_call_with(sages_core::ElementCallIntent::StartCallVoiceDm);
    }

    #[cfg(feature = "calls")]
    pub fn join_call(&self, voice_only: bool) {
        self.start_call_with(if voice_only {
            sages_core::ElementCallIntent::JoinExistingVoiceDm
        } else {
            sages_core::ElementCallIntent::JoinExisting
        });
    }

    #[cfg(feature = "calls")]
    fn start_call_with(&self, intent: sages_core::ElementCallIntent) {
        let Some(room_id) = self.active_room.get() else {
            return;
        };
        let room_name = self.active_room_name.get();
        self.start_call_in_room(room_id, room_name, intent);
    }

    #[cfg(feature = "calls")]
    fn start_call_in_room(
        &self,
        room_id: String,
        room_name: String,
        intent: sages_core::ElementCallIntent,
    ) {
        if self.call.peek().is_some() || self.call_connecting.peek().is_some() {
            return;
        }
        let attempt = self.call_attempt.get().wrapping_add(1);
        if self
            .commands
            .send(Command::StartCall {
                room_id: room_id.clone(),
                room_name: room_name.clone(),
                attempt,
                intent,
            })
            .is_ok()
        {
            self.call_attempt.set(attempt);
            self.call_connecting.set(Some(CallConnecting {
                title: room_name,
                room_id,
                intent,
                state: CallConnectingState::Progress(CallPhase::Preparing),
            }));
        }
    }

    #[cfg(feature = "calls")]
    pub fn retry_call(&self) {
        let Some(connecting) = self.call_connecting.get() else {
            return;
        };
        self.call_connecting.set(None);
        self.start_call_in_room(connecting.room_id, connecting.title, connecting.intent);
    }

    #[cfg(feature = "calls")]
    pub fn call_progress(&self, attempt: u64, phase: sages_call::ConnectingPhase) {
        if attempt != self.call_attempt.get() {
            return;
        }
        if let Some(mut connecting) = self.call_connecting.get()
            && matches!(connecting.state, CallConnectingState::Progress(_))
        {
            connecting.state = CallConnectingState::Progress(phase.into());
            self.call_connecting.set(Some(connecting));
        }
    }

    #[cfg(not(feature = "calls"))]
    pub fn start_call(&self) {}

    #[cfg(not(feature = "calls"))]
    pub fn start_voice_call(&self) {}

    #[cfg(not(feature = "calls"))]
    pub fn join_call(&self, _voice_only: bool) {}

    #[cfg(feature = "calls")]
    pub fn call_started(&self, attempt: u64, result: Result<ActiveCall, String>) {
        if attempt != self.call_attempt.get() || self.call_connecting.peek().is_none() {
            return;
        }
        match result {
            #[allow(unused_mut)]
            Ok(mut active) => {
                self.call_connecting.set(None);
                #[cfg(target_os = "android")]
                {
                    active.capture = Some(crate::platform::call_media::CaptureLease::attach(
                        attempt,
                        active.handle.clone(),
                        active.runtime.clone(),
                    ));
                    crate::platform::call_media::set_media(
                        sages_call_repose::CallMedia::Microphone,
                        true,
                    );
                    if !active.voice_only {
                        crate::platform::call_media::set_media(
                            sages_call_repose::CallMedia::Camera,
                            true,
                        );
                    }
                }
                self.call.set(Some(CallSession {
                    active: Arc::new(active),
                    attempt,
                }));
            }
            Err(error) => {
                if let Some(mut connecting) = self.call_connecting.get() {
                    connecting.state = CallConnectingState::Failed(error);
                    self.call_connecting.set(Some(connecting));
                }
            }
        }
    }

    #[cfg(feature = "calls")]
    pub fn call_ended(&self, attempt: u64) {
        if self
            .call
            .peek()
            .is_some_and(|session| session.attempt == attempt)
        {
            self.end_call();
        }
    }

    pub fn end_call(&self) {
        #[cfg(feature = "calls")]
        sages_call_repose::reset_active_call_ui();
        self.call_connecting.set(None);
        self.call.set(None);
    }

    /// Queue an incoming call. Returns whether it was newly added, so the
    /// caller only rings or notifies for a call that is actually showing.
    pub fn report_incoming_call(&self, call: IncomingCall) -> bool {
        if !self.settings.get().call_notifications_enabled {
            return false;
        }
        if self.call.peek().is_some() || self.call_connecting.peek().is_some() {
            return false;
        }
        let now = now_ms();
        if call.expires_at_ms <= now {
            return false;
        }
        let mut calls = self.incoming_calls.get();
        calls.retain(|c| c.expires_at_ms > now);
        if calls
            .iter()
            .any(|c| c.room_id == call.room_id && c.event_id == call.event_id)
        {
            self.incoming_calls.set(calls);
            return false;
        }
        calls.push(call);
        calls.sort_by(|a, b| b.ts_ms.cmp(&a.ts_ms));
        calls.truncate(5);
        self.incoming_calls.set(calls);
        true
    }

    pub fn prune_incoming_calls(&self) {
        if self.incoming_calls.peek().is_empty() {
            return;
        }
        let now = now_ms();
        let calls = self.incoming_calls.get();
        if calls.iter().all(|c| c.expires_at_ms > now) {
            return;
        }
        let (kept, expired): (Vec<IncomingCall>, Vec<IncomingCall>) =
            calls.into_iter().partition(|c| c.expires_at_ms > now);
        for call in &expired {
            if let Some(key) = self.notification_key(&call.room_id, None) {
                crate::platform::cancel_room_notifications(&key.tag());
            }
        }
        self.incoming_calls.set(kept);
    }

    pub fn dismiss_incoming_call(&self, room_id: &str, event_id: &str) {
        let calls = self.incoming_calls.get();
        let kept: Vec<IncomingCall> = calls
            .into_iter()
            .filter(|c| !(c.room_id == room_id && c.event_id == event_id))
            .collect();
        let still_ringing = kept.iter().any(|call| call.room_id == room_id);
        self.incoming_calls.set(kept);
        if !still_ringing && let Some(key) = self.notification_key(room_id, None) {
            crate::platform::cancel_room_notifications(&key.tag());
        }
    }

    pub fn decline_incoming_call(&self, room_id: String, event_id: String) {
        self.dismiss_incoming_call(&room_id, &event_id);
        if event_id.starts_with('$') {
            let _ = self
                .commands
                .send(Command::DeclineCall { room_id, event_id });
        }
    }

    pub fn answer_incoming_call(&self, call: IncomingCall) {
        #[cfg(feature = "calls")]
        {
            if self.call.peek().is_some() || self.call_connecting.peek().is_some() {
                return;
            }
            let attempt = self.call_attempt.get().wrapping_add(1);
            if self
                .commands
                .send(Command::StartCall {
                    room_id: call.room_id.clone(),
                    room_name: call.room_name.clone(),
                    attempt,
                    intent: if call.is_voice_only {
                        sages_core::ElementCallIntent::JoinExistingVoiceDm
                    } else {
                        sages_core::ElementCallIntent::JoinExisting
                    },
                })
                .is_err()
            {
                return;
            }
            self.call_attempt.set(attempt);
            let intent = if call.is_voice_only {
                sages_core::ElementCallIntent::JoinExistingVoiceDm
            } else {
                sages_core::ElementCallIntent::JoinExisting
            };
            self.call_connecting.set(Some(CallConnecting {
                title: call.room_name.clone(),
                room_id: call.room_id.clone(),
                intent,
                state: CallConnectingState::Progress(CallPhase::Preparing),
            }));
        }
        self.open_room_named(&call.room_id, &call.room_name, None);
        self.dismiss_incoming_call(&call.room_id, &call.event_id);
    }

    pub fn room_avatar_bytes(&self, room_id: &str) -> Option<Vec<u8>> {
        let profile = self.room_profile_for(room_id)?;
        let url = profile.avatar_url?;
        if !url.starts_with("mxc://") {
            return None;
        }
        let account_id = self.active_account.get()?;
        let cache_dir =
            accounts::account_store_dir(&self.data_dir, &account_id).join("image_cache");
        for px in [256u32, 128, 512, 64, 96, 192, 384] {
            for key in [Self::image_key(&url, px), Self::file_image_key(&url, px)] {
                if let Some(bytes) =
                    ImageCache::new(cache_dir.clone(), IMAGE_DISK_CACHE_BYTES).get(&key)
                {
                    return Some(bytes);
                }
            }
        }
        None
    }

    pub fn image_handle(&self, key: &str) -> Option<ImageHandle> {
        let _ = self.images_version.get();
        let tick = self.image_access.get().wrapping_add(1);
        self.image_access.set(tick);
        let mut images = self.images.borrow_mut();
        images.get_mut(key).map(|cached| {
            cached.last_used = tick;
            cached.image.handle
        })
    }

    pub fn image_loading(&self, key: &str) -> bool {
        self.image_gate.is_pending(key)
    }

    pub fn animated_image_handle(&self, key: &str) -> Option<ImageHandle> {
        let handle = self.image_handle(key)?;
        let images = self.images.borrow();
        let cached = images.get(key)?;
        let Some(source) = cached.source.as_ref() else {
            return Some(handle);
        };
        if self.settings.get().reduce_motion
            || self.app_in_background.get()
            || self.app_locked.get()
        {
            return Some(handle);
        }
        if let Some(animation) = self.animations.borrow().get(key) {
            let token = remember_with_key(format!("media:playing:{key}:{handle:?}"), || {
                std::cell::Cell::new(false)
            });
            let playing = Rc::downgrade(&token);
            if !animation.playing.borrow().ptr_eq(&playing)
                && let Some(render) = self.render_context()
            {
                animation.playing.replace(playing.clone());
                animation.started.set(Instant::now());
                animation.tick(render, playing);
            }
            return Some(animation.image.handle);
        }
        let animations = self.animations.borrow();
        let mut active_bytes = 0;
        let mut active_count = 0;
        for animation in animations.values() {
            if animation.playing.borrow().strong_count() > 0 {
                active_bytes += animation.bytes;
                active_count += 1;
            }
        }
        if active_count >= MAX_ANIMATED_IMAGES
            || active_bytes + cached.animation_bytes > MAX_ANIMATION_BYTES
        {
            return Some(handle);
        }
        let source = source.clone();
        if self.image_gate.begin(key) {
            self.load_image(key.to_owned(), source, true);
        }
        Some(handle)
    }

    fn image_key(mxc: &str, max_px: u32) -> String {
        format!("{mxc}@{max_px}")
    }

    pub fn file_image_key(mxc: &str, max_px: u32) -> String {
        format!("{mxc}@{max_px}:file")
    }

    fn encrypted_image_key(mxc: &str, encrypted: &sages_core::EncFile) -> String {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        mxc.hash(&mut hasher);
        encrypted.url.hash(&mut hasher);
        encrypted.json.hash(&mut hasher);
        format!("encrypted:{mxc}:{:x}", hasher.finish())
    }

    /// Kick off an mxc thumbnail download unless it is cached or in flight.
    pub fn request_image(&self, mxc: &str, max_px: u32) {
        self.request_media_image(mxc, max_px, None, false);
    }

    /// Download an mxc that already is a thumbnail file as-is.
    pub fn request_image_file(&self, mxc: &str, max_px: u32) {
        self.request_media_image(mxc, max_px, None, true);
    }

    fn request_media_image(
        &self,
        mxc: &str,
        max_px: u32,
        encrypted: Option<sages_core::EncFile>,
        as_file: bool,
    ) {
        let key = if let Some(encrypted) = &encrypted {
            Self::encrypted_image_key(mxc, encrypted)
        } else if as_file {
            Self::file_image_key(mxc, max_px)
        } else {
            Self::image_key(mxc, max_px)
        };
        if self.images.borrow().contains_key(&key) || !self.image_gate.begin(&key) {
            return;
        }
        self.load_image(
            key,
            ImageSource {
                mxc: mxc.to_owned(),
                max_px,
                encrypted,
                as_file,
            },
            false,
        );
    }

    fn load_image(&self, key: String, source: ImageSource, animate: bool) {
        let sent = self.commands.send(Command::LoadImage {
            key: key.clone(),
            source,
            animate,
        });
        if sent.is_err() {
            self.image_gate.succeed(&key);
        }
    }

    pub fn attachment_image(
        &self,
        attachment: &AttachmentInfo,
        max_px: u32,
        thumbnail: bool,
    ) -> Option<ImageHandle> {
        let preview = thumbnail
            .then_some(attachment.thumbnail_mxc_uri.as_deref())
            .flatten();
        let (mxc, encrypted, as_file) = if let Some(mxc) = preview {
            (mxc, attachment.thumbnail_encrypted.as_ref(), true)
        } else {
            (
                attachment.mxc_uri.as_str(),
                attachment.encrypted.as_ref(),
                false,
            )
        };
        self.media_image(mxc, max_px, encrypted, as_file)
    }

    pub fn media_previews_allowed(&self, room: &str) -> bool {
        use crate::settings::MediaPreviewsMode;
        match self.settings.get().media_previews {
            MediaPreviewsMode::On => true,
            MediaPreviewsMode::Private => self.room_profile_for(room).is_some_and(|p| p.is_dm),
            MediaPreviewsMode::Off => false,
        }
    }

    pub fn sticker_image(
        &self,
        sticker: &sages_core::StickerInfo,
        max_px: u32,
    ) -> Option<ImageHandle> {
        match sticker.thumbnail_mxc_uri.as_deref() {
            Some(mxc) => self.media_image(mxc, max_px, sticker.thumbnail_encrypted.as_ref(), true),
            None => self.media_image(&sticker.mxc_uri, max_px, sticker.encrypted.as_ref(), false),
        }
    }

    fn media_image(
        &self,
        mxc: &str,
        max_px: u32,
        encrypted: Option<&sages_core::EncFile>,
        as_file: bool,
    ) -> Option<ImageHandle> {
        if mxc.is_empty() {
            return None;
        }
        let key = if let Some(encrypted) = encrypted {
            Self::encrypted_image_key(mxc, encrypted)
        } else if as_file {
            Self::file_image_key(mxc, max_px)
        } else {
            Self::image_key(mxc, max_px)
        };
        let handle = self.animated_image_handle(&key);
        if handle.is_none() {
            self.request_media_image(mxc, max_px, encrypted.cloned(), as_file);
        }
        handle
    }

    pub fn clear_images(&self) {
        self.animations.borrow_mut().clear();
        self.images.borrow_mut().clear();
        self.image_gate.clear();
        self.images_version.set(self.images_version.get() + 1);
    }

    pub fn protocol_capabilities(&self) -> Option<Capabilities> {
        let account = self.active_account.get()?;
        if self.protocol_for_account(&account) == ProtocolKind::Matrix {
            None
        } else {
            Some(self.sdk_capabilities.get())
        }
    }

    pub fn protocol_for_account(&self, account: &str) -> ProtocolKind {
        self.accounts
            .get()
            .iter()
            .find(|a| a.id == account)
            .map(|a| a.protocol.clone())
            .unwrap_or(ProtocolKind::Matrix)
    }

    pub fn notification_key(
        &self,
        room: &str,
        thread: Option<&str>,
    ) -> Option<crate::notification_key::NotificationKey> {
        let account = self.active_account.get()?;
        let protocol = self.protocol_for_account(&account);
        Some(crate::notification_key::NotificationKey::new(
            account,
            protocol,
            room,
            thread.map(str::to_owned),
        ))
    }

    pub fn save_account_ui(&self, account: &str) {
        self.account_ui.borrow_mut().insert(
            account.to_owned(),
            AccountUiSnapshot {
                nav: self.nav.get(),
                active_room: self.active_room.get(),
                active_room_name: self.active_room_name.get(),
                thread_root_id: self.thread_root_id.get(),
                message_text: self.message_text.get(),
                reply_to: self.reply_to.get(),
                editing: self.editing.get(),
            },
        );
    }

    pub fn focus_account(
        &self,
        account: &str,
        capabilities: Option<Capabilities>,
        route: Option<Route>,
        persist_default: bool,
    ) {
        let previous = self.active_account.get();
        if let Some(previous) = previous.as_deref()
            && previous != account
        {
            self.save_account_ui(previous);
            self.reset_foreground_account();
        }
        self.sdk_capabilities.set(capabilities.unwrap_or_default());
        let snapshot = self.account_ui.borrow().get(account).cloned();
        match snapshot {
            Some(saved) => {
                self.nav.set(saved.nav);
                self.active_room.set(saved.active_room);
                self.active_room_name.set(saved.active_room_name);
                self.thread_root_id.set(saved.thread_root_id);
                self.message_text.set(saved.message_text);
                self.reply_to.set(saved.reply_to);
                self.editing.set(saved.editing);
            }
            None => {
                self.nav.set(vec![Route::Rooms]);
                self.active_room.set(None);
                self.active_room_name.set(String::new());
                self.thread_root_id.set(None);
                self.message_text.set(String::new());
                self.reply_to.set(None);
                self.editing.set(None);
            }
        }
        self.active_account.set(Some(account.to_owned()));
        if let Some(route) = route {
            self.push_route(route);
        }
        if persist_default {
            let mut file = crate::accounts::load_accounts(&self.data_dir);
            if file.active_id.as_deref() != Some(account) {
                file.active_id = Some(account.to_owned());
                crate::accounts::save_accounts(&self.data_dir, &file);
            }
        }
    }

    pub fn reset_account_state(&self) {
        self.sdk_generation.fetch_add(1, Ordering::SeqCst);
        self.sdk_login_pending.set(false);
        self.sdk_login_error.set(None);
        self.reset_foreground_account();
    }

    pub fn reset_foreground_account(&self) {
        self.sdk_capabilities.set(Capabilities::default());
        self.voice_uploads.borrow_mut().clear();
        self.close_thread();
        self.reset_read_markers();
        self.reset_scheduling();
        self.clear_images();
        self.clear_share();
        self.total_unread.set(0);
        self.bookmarks.set(Vec::new());
        self.pack_revision
            .set(self.pack_revision.get().wrapping_add(1));
        self.pack_room.borrow_mut().take();
        self.room_packs.clear();
        self.pack_updates.reset();
        self.spaces.set(Vec::new());
        self.thread_unread.set(std::collections::HashMap::new());
        self.pinned_details.set(std::collections::HashMap::new());
        self.notification_rules.set(Vec::new());
        self.search_results.set(Vec::new());
        self.verification.set(None);
        self.incoming_calls.set(Vec::new());
        self.live_sharing_rooms.set(Vec::new());
        self.attachment_downloads
            .set(std::collections::HashMap::new());
    }

    pub fn finish_image(&self, key: String) {
        self.image_gate.fail(&key, Duration::from_secs(15 * 60));
    }

    pub fn finish_image_transient(&self, key: String) {
        self.image_gate.fail(&key, Duration::from_secs(30));
    }

    pub fn image_loaded(
        &self,
        key: String,
        image: repose_core::ImageHandleGuard,
        source: Option<ImageSource>,
    ) {
        self.image_gate.succeed(&key);
        self.animations.borrow_mut().remove(&key);
        let tick = self.image_access.get().wrapping_add(1);
        self.image_access.set(tick);
        {
            let mut map = self.images.borrow_mut();
            map.insert(
                key,
                CachedImage {
                    image,
                    last_used: tick,
                    source,
                    animation_bytes: 0,
                },
            );
            while map.len() > 1024 {
                let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, image)| image.last_used)
                    .map(|(key, _)| key.clone())
                else {
                    break;
                };
                map.remove(&oldest);
                self.animations.borrow_mut().remove(&oldest);
            }
        }
        self.images_version.set(self.images_version.get() + 1);
    }

    pub fn install_animation(
        &self,
        key: &str,
        render: &RenderContext,
        decoded: Option<DecodedAnimation>,
    ) {
        self.image_gate.succeed(key);
        let Some(decoded) = decoded else {
            if let Some(cached) = self.images.borrow_mut().get_mut(key) {
                cached.source = None;
            }
            return;
        };
        let bytes: u64 = decoded
            .frames
            .iter()
            .map(|(rgba, _)| rgba.len() as u64)
            .sum();
        {
            let mut images = self.images.borrow_mut();
            let Some(cached) = images.get_mut(key) else {
                return;
            };
            if bytes > MAX_ANIMATION_BYTES {
                cached.source = None;
                return;
            }
            cached.animation_bytes = bytes;
        }
        {
            let mut animations = self.animations.borrow_mut();
            animations.remove(key);
            while !animations.is_empty()
                && (animations.len() >= MAX_ANIMATED_IMAGES
                    || animation_bytes(&animations) + bytes > MAX_ANIMATION_BYTES)
            {
                let Some(oldest) = animations
                    .iter()
                    .filter(|(_, animation)| animation.playing.borrow().strong_count() == 0)
                    .min_by_key(|(_, animation)| animation.started.get())
                    .map(|(key, _)| key.clone())
                else {
                    return;
                };
                animations.remove(&oldest);
            }
        }
        let image = repose_core::ImageHandleGuard::new(render);
        repose_core::set_image_intrinsic_size(image.handle, decoded.width, decoded.height);
        render.set_image_rgba8(
            image.handle,
            decoded.width,
            decoded.height,
            decoded.frames[0].0.clone(),
            true,
        );
        let animation = AnimatedImage {
            image,
            width: decoded.width,
            height: decoded.height,
            frames: decoded
                .frames
                .into_iter()
                .map(|(rgba, delay_ms)| AnimatedFrame { rgba, delay_ms })
                .collect(),
            started: std::cell::Cell::new(Instant::now()),
            index: std::cell::Cell::new(0),
            playing: Default::default(),
            timer: Default::default(),
            bytes,
        };
        self.animations
            .borrow_mut()
            .insert(key.to_owned(), Rc::new(animation));
        self.images_version
            .set(self.images_version.get().wrapping_add(1));
    }

    pub fn refresh_push(&self, force: bool) {
        if !crate::platform::supports_unified_push()
            || !crate::platform::notifications_granted()
            || !self.settings.get().notifications_enabled
            || self.active_account.get().is_none()
        {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            crate::platform::register_unified_push();
            if let Some(endpoint) = crate::platform::unified_push_endpoint() {
                self.register_pusher(crate::notifications::Source::UnifiedPush(endpoint), force);
            }
        }
        #[cfg(target_family = "wasm")]
        self.register_pusher(crate::notifications::Source::Browser, force);
    }

    pub fn register_pusher(&self, source: crate::notifications::Source, force: bool) {
        let settings = self.settings.get();
        if settings.notifications_enabled && crate::platform::notifications_granted() {
            let _ = self.commands.send(Command::RegisterPusher {
                source,
                force,
                lang: crate::l10n::tag_for(settings.language),
            });
        }
    }

    fn lock_app(&self) {
        if !self.app_locked.get() {
            self.app_lock_episode
                .set(self.app_lock_episode.get().wrapping_add(1));
            self.app_locked.set(true);
        }
    }

    pub fn request_credential(&self, purpose: CredentialPurpose) {
        if !cfg!(target_os = "android")
            || !self.settings.get().app_lock_enabled
            || self.credential_request.get().is_some()
            || self.app_in_background.get()
            || self.app_locked.get() != (purpose == CredentialPurpose::Unlock)
        {
            return;
        }
        let request = self.credential_id.get().wrapping_add(1);
        self.credential_id.set(request);
        self.credential_request.set(Some(purpose));
        #[cfg(target_os = "android")]
        {
            let tx = self.ui_events.clone();
            let title = crate::l10n::text("sages_is_locked");
            let subtitle = crate::l10n::text("unlock_with_biometrics_or_device_pin");
            std::thread::spawn(move || {
                let success = crate::platform::request_app_unlock(&title, &subtitle);
                let _ = tx.send(Event::AppCredentialResult { request, success });
            });
        }
    }

    pub fn finish_credential(&self, request: u64, success: bool) {
        if self.credential_id.get() != request {
            return;
        }
        let Some(purpose) = self.credential_request.get() else {
            return;
        };
        self.credential_request.set(None);
        match purpose {
            CredentialPurpose::DisableLock if success => {
                self.update_settings(|settings| settings.app_lock_enabled = false);
            }
            CredentialPurpose::DisableLock => crate::app::show_error(crate::l10n::text(
                "authentication_required_to_disable_app_lock",
            )),
            CredentialPurpose::Unlock if success && self.app_in_background.get() => {
                self.unlock_on_resume.set(true);
            }
            CredentialPurpose::Unlock if success => self.app_locked.set(false),
            CredentialPurpose::Unlock => {}
        }
    }

    pub fn set_backgrounded(&self, background: bool, at: Instant) {
        if self.app_in_background.get() == background {
            return;
        }
        self.app_in_background.set(background);
        let settings = self.settings.get();
        if !cfg!(target_os = "android") || !settings.app_lock_enabled {
            return;
        }
        let timeout = settings.app_lock_timeout.seconds();
        if background {
            self.app_backgrounded_at.set(Some(at));
            if timeout == 0 {
                self.lock_app();
            }
        } else if self.unlock_on_resume.take() {
            self.app_backgrounded_at.set(None);
            self.app_locked.set(false);
        } else if let Some(since) = self.app_backgrounded_at.take()
            && timeout >= 0
            && at.duration_since(since).as_secs() >= timeout as u64
        {
            self.lock_app();
        }
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut next = self.settings.get();
        let before = next.clone();
        f(&mut next);
        if cfg!(target_os = "android") && next.app_lock_enabled != before.app_lock_enabled {
            self.app_backgrounded_at.set(None);
            self.unlock_on_resume.set(false);
            self.credential_request.set(None);
            if next.app_lock_enabled {
                self.lock_app();
            } else {
                self.app_locked.set(false);
            }
        }
        crate::settings_file::save_settings(&next);
        let font_changed = before.app_font != next.app_font;
        self.settings.set(next);
        crate::theme::apply(&self.settings.get());
        let live_min_distance = self.settings.get().live_location_min_distance_meters;
        if (before.live_location_min_distance_meters - live_min_distance).abs() > f64::EPSILON {
            let _ = self
                .commands
                .send(Command::SetLiveLocationMinDistance(live_min_distance));
        }
        if before.screen_security_enabled != self.settings.get().screen_security_enabled {
            let _ = self.commands.send(Command::SetScreenSecurity(
                self.settings.get().screen_security_enabled,
            ));
        }
        let current = self.settings.get();
        if before.notifications_enabled != current.notifications_enabled
            || before.language != current.language
        {
            if current.notifications_enabled {
                self.refresh_push(true);
            } else {
                self.notifications.reset();
            }
        }
        if before.auto_download_photos != current.auto_download_photos
            || before.auto_download_audio != current.auto_download_audio
            || before.auto_download_video != current.auto_download_video
            || before.auto_download_documents != current.auto_download_documents
        {
            let _ = self.commands.send(Command::SetAutoDownloadRules {
                rules: auto_download_rules(&current),
            });
        }
        if before.presence != self.settings.get().presence
            || before.status_message != self.settings.get().status_message
        {
            let settings = self.settings.get();
            let _ = self.commands.send(Command::SetPresence {
                state: settings.presence,
                status_msg: (!settings.status_message.trim().is_empty())
                    .then(|| settings.status_message.clone()),
            });
        }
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
                let _ = repose_text::unregister_font_as("Open Sans");
            }
        }
    }

    pub fn select_room_member(&self, target: crate::components::message_sheets::RoomMemberTarget) {
        if target.user_id.trim().is_empty()
            || self.active_user_id().as_deref() == Some(target.user_id.as_str())
        {
            return;
        }
        self.room_member_target.set(Some(target));
    }

    pub fn clear_room_member(&self) {
        self.room_member_target.set(None);
    }

    pub fn active_user_id(&self) -> Option<String> {
        let active = self.active_account.get();
        self.accounts
            .get()
            .iter()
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
        space_id: Option<String>,
    ) {
        self.create_room_busy.set(true);
        self.create_room_error.set(None);
        let _ = self.commands.send(Command::CreateRoom {
            name,
            topic,
            invitees,
            is_public,
            room_alias,
            space_id,
        });
    }

    pub fn room_privacy(&self, room: &str) -> accounts::RoomPrivacy {
        let active = self.active_account.get();
        self.accounts.with(|accounts| {
            accounts
                .iter()
                .find(|account| Some(&account.id) == active.as_ref())
                .and_then(|account| account.room_privacy.get(room))
                .copied()
                .unwrap_or_default()
        })
    }

    pub fn update_room_privacy(&self, room: &str, update: impl FnOnce(&mut accounts::RoomPrivacy)) {
        let Some(active) = self.active_account.get() else {
            return;
        };
        let mut file = accounts::load_accounts(&self.data_dir);
        if let Some(account) = file
            .accounts
            .iter_mut()
            .find(|account| account.id == active)
        {
            let privacy = account.room_privacy.entry(room.to_owned()).or_default();
            update(privacy);
            if privacy.read_receipts.is_none() && privacy.typing.is_none() {
                account.room_privacy.remove(room);
            }
            accounts::save_accounts(&self.data_dir, &file);
            self.accounts.set(file.accounts);
        }
    }

    pub fn share_history_on_invite(&self) -> bool {
        let active = self.active_account.get();
        self.accounts.with(|accounts| {
            accounts
                .iter()
                .find(|account| Some(&account.id) == active.as_ref())
                .is_none_or(|account| account.share_history_on_invite)
        })
    }

    pub fn set_share_history_on_invite(&self, enabled: bool) {
        let Some(active) = self.active_account.get() else {
            return;
        };
        let mut file = accounts::load_accounts(&self.data_dir);
        if let Some(account) = file
            .accounts
            .iter_mut()
            .find(|account| account.id == active)
        {
            account.share_history_on_invite = enabled;
            accounts::save_accounts(&self.data_dir, &file);
            self.accounts.set(file.accounts);
        }
    }

    pub fn reload_accounts(&self) {
        let file = accounts::load_accounts(&self.data_dir);
        self.accounts.set(file.accounts);
        self.active_account.set(file.active_id);
    }

    pub fn toggle_message_selection(&self, event_id: &str) {
        let mut selected = self.selected_messages.get();
        if let Some(pos) = selected.iter().position(|id| id == event_id) {
            selected.remove(pos);
        } else {
            selected.push(event_id.to_string());
        }
        if selected.is_empty() {
            self.message_selection.set(false);
        }
        self.selected_messages.set(selected);
    }

    pub fn enter_message_selection(&self, event_id: &str) {
        self.message_selection.set(true);
        self.selected_messages.set(vec![event_id.to_string()]);
    }

    pub fn clear_message_selection(&self) {
        self.message_selection.set(false);
        self.selected_messages.set(Vec::new());
    }

    pub fn select_all_visible_messages(&self) {
        let ids = self
            .messages
            .get()
            .iter()
            .map(|m| m.event_id.clone())
            .collect();
        self.selected_messages.set(ids);
    }

    pub fn set_push_rule_ui(&self, rule_id: &str, enabled: bool) {
        let mut rules = self.notification_rules.get();
        for rule in rules.iter_mut() {
            if rule.0 == rule_id {
                rule.2 = enabled;
            }
        }
        self.notification_rules.set(rules);
    }

    pub fn is_bookmarked(&self, room_id: &str, event_id: &str) -> bool {
        !event_id.is_empty()
            && self
                .bookmarks
                .get()
                .iter()
                .any(|b| b.room_id == room_id && b.event_id == event_id)
    }

    pub fn set_join_room_input(&self, value: String) {
        self.join_room_input.set(value);
    }

    pub fn request_local_thumbnail(&self, attachment: &crate::store::AttachmentUi) {
        if !attachment.as_sticker
            && (attachment.mime.starts_with("image/") || attachment.mime.starts_with("video/"))
            && self.image_handle(&attachment.preview_key).is_none()
            && self.image_gate.begin_local(&attachment.preview_key)
        {
            let _ = self.commands.send(Command::LocalThumbnail {
                key: attachment.preview_key.clone(),
                path: attachment.path.clone(),
            });
        }
    }

    pub fn add_attachment(&self, attachment: crate::store::AttachmentUi) {
        self.request_local_thumbnail(&attachment);
        let mut attachments = self.attachments.get();
        attachments.push(attachment);
        self.attachments.set(attachments);
    }

    pub fn remove_attachment(&self, index: usize) {
        let mut attachments = self.attachments.get();
        if index < attachments.len() {
            attachments.remove(index);
            self.attachments.set(attachments);
        }
    }

    pub fn send_thread_composer(&self, room_id: &str, root_event_id: &str) {
        self.submit_composer(room_id, Some(root_event_id));
    }

    pub fn begin_message_edit(&self, event: sages_core::MessageEvent) {
        crate::components::scheduled::save_edit(self);
        if self.editing.get().is_none() && self.scheduled_edit.get().is_none() {
            *self.composer_backup.borrow_mut() = self.message_text.get();
        }
        self.scheduled_edit.set(None);
        self.reply_to.set(None);
        self.message_text
            .set(crate::components::markdown::edit_draft(&event));
        self.editing.set(Some(event));
    }

    pub fn cancel_message_edit(&self) {
        if self.scheduled_edit.get().is_some() {
            crate::components::scheduled::save_edit(self);
            self.scheduled_edit.set(None);
            self.message_text.set(self.composer_backup.take());
        } else if self.editing.get().is_some() {
            self.editing.set(None);
            let backup = std::mem::take(&mut *self.composer_backup.borrow_mut());
            self.message_text.set(backup);
        }
    }

    pub fn finish_message_edit(&self) {
        self.editing.set(None);
        let backup = std::mem::take(&mut *self.composer_backup.borrow_mut());
        self.message_text.set(backup);
    }

    pub fn begin_scheduled_edit(&self, entry: crate::components::scheduled::Entry) {
        crate::components::scheduled::save_edit(self);
        if self.editing.get().is_none() && self.scheduled_edit.get().is_none() {
            *self.composer_backup.borrow_mut() = self.message_text.get();
        }
        self.editing.set(None);
        self.reply_to.set(None);
        self.message_text.set(entry.draft().to_owned());
        self.scheduled_edit.set(Some(entry));
    }

    pub fn reset_scheduling(&self) {
        crate::components::scheduled::save_edit(self);
        self.scheduled_pending.set(Default::default());
        self.scheduled_server.set(Vec::new());
        self.scheduled_revision.set(0);
        self.scheduled_edit.set(None);
        self.schedule_action.set(None);
    }

    pub fn finish_scheduling(&self, room: &str) {
        if self.scheduled_edit.get().is_some() {
            self.scheduled_edit.set(None);
            self.message_text.set(self.composer_backup.take());
        } else {
            self.message_text.set(String::new());
            self.save_room_draft(room, "");
        }
    }

    pub fn send_composer(&self, room_id: &str) {
        self.submit_composer(room_id, None);
    }

    pub fn message_too_long(&self, room_id: &str, body: &str, formatted: Option<&str>) -> bool {
        let bytes = body.len() + formatted.map(str::len).unwrap_or(0);
        let encrypted = self
            .rooms
            .get()
            .iter()
            .find(|room| room.room_id == room_id)
            .map(|room| room.is_encrypted)
            .unwrap_or(false);
        bytes > if encrypted { 46 * 1024 } else { 60 * 1024 }
    }

    pub fn save_room_draft(&self, room_id: &str, text: &str) {
        let Some(account) = self.active_account.get().filter(|_| !room_id.is_empty()) else {
            return;
        };
        let key = account_draft_key(&account, room_id);
        let mut drafts = self.room_drafts.borrow_mut();
        if text.trim().is_empty() {
            drafts.remove(&key);
        } else {
            drafts.insert(key, text.to_string());
        }
        drop(drafts);
        let owner = ACTIVE_STORE.with_borrow(Clone::clone);
        self.draft_save.call(move || {
            if let Some(store) = owner.and_then(|weak| weak.upgrade()) {
                store.persist_room_drafts();
            }
        });
    }

    pub fn clear_scheduled_draft(&self, account: &str, room: &str, submitted: &str) {
        let key = account_draft_key(account, room);
        if self
            .room_drafts
            .borrow()
            .get(&key)
            .is_some_and(|s| s == submitted)
        {
            self.room_drafts.borrow_mut().remove(&key);
            self.persist_room_drafts();
        }
        if self.active_account.get().as_deref() != Some(account)
            || self.active_room.get().as_deref() != Some(room)
            || self.thread_root_id.get().is_some()
        {
            return;
        }
        if self.editing.get().is_some() || self.scheduled_edit.get().is_some() {
            if self.composer_backup.borrow().as_str() == submitted {
                self.composer_backup.take();
            }
        } else if self.message_text.get() == submitted {
            self.message_text.set(String::new());
        }
    }

    pub fn room_drafts_snapshot(&self) -> HashMap<String, String> {
        let Some(account) = self.active_account.get() else {
            return HashMap::new();
        };
        let prefix = account_draft_key(&account, "");
        self.room_drafts
            .borrow()
            .iter()
            .filter_map(|(key, text)| {
                key.strip_prefix(&prefix)
                    .map(|room| (room.to_owned(), text.clone()))
            })
            .collect()
    }

    pub(crate) fn stash_composer_backup(&self) {
        *self.composer_backup.borrow_mut() = self.message_text.get();
    }

    pub(crate) fn room_draft(&self, room_id: &str) -> String {
        let Some(account) = self.active_account.get() else {
            return String::new();
        };
        self.room_drafts
            .borrow()
            .get(&account_draft_key(&account, room_id))
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn persist_room_drafts(&self) {
        self.draft_save.cancel_pending();
        crate::components::scheduled::save_edit(self);
        let encoded = crate::drafts::encode_room_drafts(&self.room_drafts.borrow());
        if self.settings.get().room_drafts_json != encoded {
            self.update_settings(|settings| settings.room_drafts_json = encoded);
        }
    }

    pub(crate) fn send_typed_message(
        &self,
        room: &str,
        body: String,
        formatted_body: Option<String>,
        send_type: MessageSendType,
        thread_root: Option<&str>,
    ) -> bool {
        let reply = self.reply_to.get();
        let command = Command::SendTypedMessage {
            revision: self.thread_revision.get(),
            account: self.active_account.get(),
            room_id: room.to_owned(),
            body,
            formatted_body,
            send_type,
            thread_root: thread_root.map(str::to_owned),
            reply_to: reply.as_ref().map(|event| event.event_id.clone()),
            draft: thread_root.map(|_| {
                Box::new(ThreadDraft {
                    text: self.message_text.get(),
                    reply,
                })
            }),
        };
        if self.commands.send(command).is_err() {
            crate::app::show_snackbar(crate::l10n::text("no_connection"));
            return false;
        }
        true
    }

    fn submit_composer_protocol(
        &self,
        room_id: &str,
        thread_root: Option<&str>,
        body: String,
        formatted_body: Option<String>,
    ) {
        let capabilities = self.sdk_capabilities.get();
        if let Some(editing) = self.editing.get() {
            if body.is_empty() {
                return;
            }
            if !capabilities.edits {
                crate::app::show_snackbar(crate::l10n::text("failed_to_edit_message"));
                return;
            }
            let _ = self.commands.send(Command::SdkEdit {
                chat_id: room_id.to_string(),
                message_id: editing.event_id,
                body,
            });
            return;
        }
        let has_attachments = !self.attachments.get().is_empty();
        if body.is_empty() && !has_attachments {
            return;
        }
        if has_attachments {
            if !capabilities.media_upload {
                crate::app::show_snackbar(crate::l10n::text("failed_to_send_attachment"));
                return;
            }
            let items = self.attachments.get();
            let reply_to_event_id = self.reply_to.get().map(|event| event.event_id);
            let _ = self.commands.send(Command::SdkSendAttachments {
                chat_id: room_id.to_string(),
                thread_root: thread_root.map(str::to_owned),
                items,
                caption: if body.is_empty() { None } else { Some(body) },
                formatted_caption: formatted_body,
                reply_to_event_id,
            });
            self.attachments.set(Vec::new());
            self.clear_sent_composer(room_id, thread_root);
            return;
        }
        let reply_to = self.reply_to.get().map(|event| event.event_id);
        let _ = self.commands.send(Command::SdkSend {
            chat_id: room_id.to_string(),
            body,
            formatted_body,
            reply_to,
            thread_root: thread_root.map(str::to_owned),
        });
        self.clear_sent_composer(room_id, thread_root);
    }

    fn submit_composer(&self, room_id: &str, thread_root: Option<&str>) {
        let protocol = self
            .active_account
            .get()
            .is_some_and(|account| self.protocol_for_account(&account) != ProtocolKind::Matrix);
        let draft = self.message_text.get();
        if !protocol
            && self.editing.get().is_none()
            && self.attachments.get().is_empty()
            && crate::components::slash_commands::handle(self, room_id, &draft, thread_root)
        {
            return;
        }
        let draft = draft.trim().to_owned();
        let (body, formatted_body) = crate::components::markdown::parse_composer_markdown(&draft)
            .map(|parsed| (parsed.plain_body, Some(parsed.formatted_body)))
            .unwrap_or_else(|| (draft.to_owned(), None));
        let has_attachments = !self.attachments.get().is_empty();
        if self.message_too_long(room_id, &body, formatted_body.as_deref()) {
            crate::app::show_snackbar(crate::l10n::text("message_too_long"));
            return;
        }
        if protocol {
            self.submit_composer_protocol(room_id, thread_root, body, formatted_body);
            return;
        }
        if let Some(editing) = self.editing.get() {
            let is_caption = editing.attachment.is_some();
            if !body.is_empty() || is_caption {
                let _ = self.commands.send(Command::EditMessage {
                    room_id: room_id.to_string(),
                    event_id: editing.event_id,
                    body,
                    formatted_body,
                    is_caption,
                    is_emote: editing.event_type == sages_core::EventType::Emote,
                });
            }
            return;
        }
        if body.is_empty() && !has_attachments {
            return;
        }
        if has_attachments {
            let items = self.attachments.get();
            let reply_to = self.reply_to.get().map(|event| event.event_id);
            let _ = self.commands.send(Command::SendAttachments {
                revision: self.thread_revision.get(),
                account: self.active_account.get(),
                room_id: room_id.to_string(),
                thread_root: thread_root.map(str::to_owned),
                items,
                caption: if body.is_empty() { None } else { Some(body) },
                formatted_caption: formatted_body,
                reply_to_event_id: reply_to,
            });
        } else if let Some(root) = thread_root {
            if !self.send_typed_message(
                room_id,
                body,
                formatted_body,
                MessageSendType::Text,
                Some(root),
            ) {
                return;
            }
        } else if let Some(replying) = self.reply_to.get() {
            let _ = self.commands.send(Command::SendReply {
                room_id: room_id.to_string(),
                body,
                formatted_body,
                reply_to_event_id: replying.event_id,
            });
        } else {
            let _ = self.commands.send(Command::SendMarkdownMessage {
                room_id: room_id.to_string(),
                body,
                formatted_body,
            });
        }
        self.attachments.set(Vec::new());
        self.clear_sent_composer(room_id, thread_root);
    }

    pub(crate) fn clear_sent_composer(&self, room_id: &str, thread_root: Option<&str>) {
        if thread_root.is_none()
            && self.settings.get().auto_mark_read_trigger
                == crate::settings::AutoMarkReadTrigger::OnSend
        {
            self.mark_room_read(room_id);
        }
        self.reply_to.set(None);
        self.message_text.set(String::new());
        let draft_key = match thread_root {
            Some(root) => thread_draft_key(room_id, root),
            None => room_id.to_string(),
        };
        self.save_room_draft(&draft_key, "");
        self.persist_room_drafts();
    }

    pub fn share_live_location(&self, room_id: String, duration_minutes: u32) {
        self.live_location_busy.set(true);
        self.live_sharing_error.set(None);
        let _ = self.commands.send(Command::ShareLiveLocation {
            room_id,
            duration_minutes,
        });
    }

    pub fn stop_live_location(&self, room_id: String) {
        self.live_location_busy.set(true);
        let _ = self.commands.send(Command::StopLiveLocation { room_id });
    }

    pub fn open_location_picker(&self) {
        self.picker_initial.set(None);
        self.picker_centering.set(false);
        self.location_picker_open.set(true);
        self.request_current_location();
    }

    pub fn request_current_location(&self) {
        let _ = self.commands.send(Command::RequestCurrentLocation);
    }

    pub fn center_picker_on_me(&self) {
        self.picker_centering.set(true);
        self.request_current_location();
    }

    pub fn ensure_link_preview(&self, event: &sages_core::MessageEvent, encrypted: bool) {
        if event.is_redacted || event.event_id.is_empty() || self.protocol_capabilities().is_some()
        {
            return;
        }
        let settings = self.settings.get();
        let allowed = match settings.link_previews {
            crate::settings::LinkPreviewsMode::On => true,
            crate::settings::LinkPreviewsMode::UnencryptedOnly => !encrypted,
            crate::settings::LinkPreviewsMode::Off => false,
        };
        if !allowed
            || self.link_previews.peek().contains_key(&event.event_id)
            || self.link_preview_inflight.peek().contains(&event.event_id)
        {
            return;
        }
        let Some(url) = first_link_in(&event.body, event.formatted_body.as_deref()) else {
            let mut previews = self.link_previews.get();
            previews.insert(event.event_id.clone(), None);
            self.link_previews.set(previews);
            return;
        };
        let mut inflight = self.link_preview_inflight.get();
        inflight.insert(event.event_id.clone());
        self.link_preview_inflight.set(inflight);
        let _ = self.commands.send(Command::FetchLinkPreview {
            event_id: event.event_id.clone(),
            url,
        });
    }

    pub fn send_picked_location(&self, room_id: String, lat: f64, lon: f64) {
        self.location_picker_sending.set(true);
        let _ = self
            .commands
            .send(Command::SendPickedLocation { room_id, lat, lon });
    }

    pub fn set_search_query(&self, query: String) {
        self.search_query.set(query);
    }

    fn load_search_history(&self) {
        let raw = self.settings.get().search_history_json;
        if raw.trim().is_empty() {
            return;
        }
        if let Ok(history) = serde_json::from_str::<Vec<String>>(&raw) {
            self.search_history.set(history);
        }
    }

    fn persist_search_history(&self) {
        let encoded = serde_json::to_string(&self.search_history.get()).unwrap_or_default();
        self.update_settings(|settings| {
            settings.search_history_json = encoded;
        });
    }

    pub fn record_push_history(&self, platform: &str, raw: &str, summary: String) {
        let mut entries = self.push_history.get();
        let id = entries.first().map(|entry| entry.id + 1).unwrap_or(1);
        let timestamp_ms = now_ms();
        entries.insert(
            0,
            PushHistoryEntry {
                id,
                timestamp_ms,
                platform: platform.to_owned(),
                raw: raw.chars().take(4000).collect(),
                summary,
            },
        );
        entries.truncate(50);
        self.push_history.set(entries);
    }

    pub fn remove_search_history(&self, query: &str) {
        let mut history = self.search_history.get();
        history.retain(|q| q != query);
        self.search_history.set(history);
        self.persist_search_history();
    }

    pub fn clear_search_history(&self) {
        self.search_history.set(Vec::new());
        self.persist_search_history();
    }

    pub fn clear_search(&self) {
        self.search_generation.fetch_add(1, Ordering::SeqCst);
        self.search_next_offset.set(None);
        self.search_query.set(String::new());
        self.search_results.set(Vec::new());
        self.search_error.set(None);
        self.search_loading.set(false);
        self.search_appending.set(false);
    }

    pub fn record_search(&self, query: &str) {
        if self.search_scoped_room.get().is_some() {
            return;
        }
        let normalized = query.trim();
        if normalized.chars().count() < 2 {
            return;
        }
        let mut history = self.search_history.get();
        history.retain(|q| !q.eq_ignore_ascii_case(normalized));
        history.insert(0, normalized.to_string());
        history.truncate(20);
        self.search_history.set(history);
        self.persist_search_history();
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

    pub fn send_receipt_setting(&self, room: &str) -> bool {
        self.room_privacy(room)
            .read_receipts
            .unwrap_or_else(|| self.settings.get().send_read_receipts)
    }

    pub fn send_typing_setting(&self, room: &str) -> bool {
        self.room_privacy(room)
            .typing
            .unwrap_or_else(|| self.settings.get().send_typing_indicators)
    }

    pub fn begin_probe(&self) {
        let generation = self.probe_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let homeserver = self.homeserver.get().trim().to_string();
        if homeserver.is_empty() {
            self.homeserver_details.set(None);
            self.checking_server.set(false);
            return;
        }
        self.status.set(None);
        let _ = self.commands.send(Command::ProbeHomeserver {
            homeserver,
            generation,
        });
    }

    pub fn start_browser_login(&self, method: BrowserLogin) {
        let homeserver = self.homeserver.get().trim().to_owned();
        if self.busy.get() || homeserver.is_empty() {
            return;
        }
        self.busy.set(true);
        self.status.set(None);
        self.sso_in_progress
            .set(matches!(method, BrowserLogin::Sso));
        self.oauth_in_progress
            .set(matches!(method, BrowserLogin::OAuth));
        let attempt = self.browser_login_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let (cancel, cancelled) = oneshot::channel();
        self.browser_login_cancel.replace(Some(cancel));
        if self
            .commands
            .send(Command::LoginInBrowser {
                homeserver,
                method,
                cancelled,
                attempt,
                browser_generation: self.browser_login_generation.clone(),
            })
            .is_err()
        {
            self.cancel_browser_login();
            self.status.set(Some(crate::l10n::text("no_connection")));
        }
    }

    pub fn cancel_browser_login(&self) {
        self.browser_login_generation.fetch_add(1, Ordering::SeqCst);
        if self.browser_login_cancel.take().is_some() {
            log::debug!("cleared pending browser login");
        }
        self.sso_in_progress.set(false);
        self.oauth_in_progress.set(false);
        self.busy.set(false);
    }

    pub fn is_current_browser_login(&self, attempt: u64) -> bool {
        self.browser_login_generation.load(Ordering::SeqCst) == attempt
    }

    pub fn is_current_probe(&self, generation: u64) -> bool {
        self.probe_generation.load(Ordering::SeqCst) == generation
    }

    pub fn push_route(&self, route: Route) {
        self.mark_on_close();
        if let Route::RoomInfo { room_id } | Route::SpaceSettings { space_id: room_id } = &route {
            self.room_info.set(None);
            self.room_info_loading.set(true);
            let _ = self.commands.send(Command::LoadRoomInfo {
                room_id: room_id.clone(),
            });
        }
        if let Route::MediaGallery { .. } = &route {
            self.media_gallery_events.set(Rc::new(Vec::new()));
            self.media_gallery_has_more.set(false);
        }
        if matches!(route, Route::Bookmarks) && !self.bookmarks_loading.get() {
            self.bookmarks_loading.set(true);
            let _ = self.commands.send(Command::LoadBookmarks);
        }
        if matches!(route, Route::NotificationRules) && !self.notification_rules_loading.get() {
            self.notification_rules_loading.set(true);
            let _ = self.commands.send(Command::LoadNotificationSettings);
        }
        if matches!(route, Route::Wallpaper | Route::RoomWallpaper { .. })
            && !self.wallpaper_loading.get()
        {
            self.wallpaper_loading.set(true);
            let _ = self.commands.send(Command::LoadWallpaper { room_id: None });
        }
        if matches!(route, Route::Spaces) && !self.spaces_loading.get() {
            self.spaces_loading.set(true);
            let _ = self.commands.send(Command::LoadSpaces);
        }
        self.load_space_detail(&route);
        if matches!(route, Route::MediaCache) && !self.media_cache_loading.get() {
            self.media_cache_loading.set(true);
            let _ = self
                .commands
                .send(Command::LoadMediaCache { room_id: None });
        }
        if let Route::MediaGallery { room_id } = &route {
            self.media_gallery_loading.set(true);
            let _ = self.commands.send(Command::LoadMediaGallery {
                room_id: room_id.clone(),
                limit: MEDIA_GALLERY_PAGE,
            });
        }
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
        if self.message_selection.get()
            && matches!(
                self.current_route(),
                Some(Route::Room { .. } | Route::Thread { .. })
            )
        {
            self.clear_message_selection();
            return;
        }
        let mut stack = self.nav.get();
        if stack.len() > 1 {
            self.mark_on_close();
            match stack.pop() {
                Some(Route::Room { .. }) => self.persist_room_drafts(),
                Some(Route::Thread { .. }) => self.close_thread(),
                Some(Route::ShareReceiver) => self.clear_share(),
                Some(Route::Connect) => {
                    if self.browser_login_cancel.borrow().is_some() {
                        self.cancel_browser_login();
                    }
                    self.adding_account.set(false);
                    self.password.set(String::new());
                }
                _ => {}
            }
            if let Some(route) = stack.last() {
                self.load_space_detail(route);
                if let Route::Room { room_id, .. } = route {
                    self.refresh_read_markers(room_id);
                }
            }
            self.nav.set(stack);
        }
    }

    fn load_space_detail(&self, route: &Route) {
        if let Route::SpaceDetail { space_id, .. } = route {
            self.space_children.set(Vec::new());
            self.space_hierarchy_next.set(None);
            self.load_space_hierarchy(space_id, None);
        }
    }

    pub fn load_space_hierarchy(&self, space_id: &str, from: Option<String>) {
        let generation = self.space_hierarchy_generation.get().wrapping_add(1);
        self.space_hierarchy_generation.set(generation);
        self.space_hierarchy_loading.set(true);
        let _ = self.commands.send(Command::LoadSpaceHierarchy {
            space_id: space_id.to_owned(),
            from,
            generation,
        });
    }

    pub fn current_route(&self) -> Option<Route> {
        self.nav.get().last().cloned()
    }

    pub fn open_room_search(&self, room: String) {
        self.clear_search();
        self.search_scoped_room.set(Some(room));
        self.room_search_open.set(true);
    }

    pub fn open_search(&self, room: Option<String>) {
        self.clear_search();
        self.search_scoped_room.set(room);
        self.push_route(Route::Search);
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

    pub fn room_profile_for(&self, room_id: &str) -> Option<sages_core::RoomProfile> {
        if let Some(profile) = self
            .active_room_profile
            .get()
            .filter(|profile| profile.room_id == room_id)
        {
            return Some(profile);
        }
        self.rooms
            .get()
            .iter()
            .find(|room| room.room_id == room_id)
            .map(|room| sages_core::RoomProfile {
                room_id: room.room_id.clone(),
                name: room.name.clone(),
                topic: room.topic.clone(),
                topic_html: None,
                member_count: room.member_count as u64,
                is_encrypted: room.is_encrypted,
                is_dm: room.is_dm,
                is_public: false,
                avatar_url: room.avatar_url.clone(),
                canonical_alias: None,
                alt_aliases: Vec::new(),
                room_version: None,
            })
    }

    pub fn room_image_packs(
        &self,
        room: &str,
    ) -> Option<Result<Rc<Vec<ImagePackSummary>>, String>> {
        if self.pack_room.borrow().as_deref() != Some(room) {
            self.reload_image_packs(room);
        }
        self.room_packs.value()
    }

    pub fn reload_image_packs(&self, room: &str) {
        self.pack_room.replace(Some(room.to_owned()));
        let room = room.to_owned();
        self.room_packs.start(self, move |core| async move {
            core.list_image_packs(room).await
        });
    }

    pub fn invalidate_image_packs(&self) {
        self.pack_revision
            .set(self.pack_revision.get().wrapping_add(1));
        if let Some(room) = self.thread_room_id.get().or_else(|| self.active_room.get()) {
            self.reload_image_packs(&room);
        }
    }

    pub fn reaction_shortcode(&self, room: &str, key: &str) -> Option<String> {
        if !key.starts_with("mxc://") {
            return None;
        }
        self.room_image_packs(room)?
            .ok()?
            .iter()
            .flat_map(|pack| &pack.images)
            .find(|image| image.mxc_url == key)
            .map(|image| image.shortcode.clone())
    }

    pub fn react(&self, room: &str, event: &str, thread: Option<&str>, key: String) {
        if event.trim().is_empty()
            || key.trim().is_empty()
            || self.chat_permissions.get().is_some_and(|permissions| {
                permissions.send_reaction.presentation != sages_core::ActionPresentation::Enabled
            })
        {
            return;
        }
        if let Some(account) = self.active_account.get()
            && self.protocol_for_account(&account) != ProtocolKind::Matrix
        {
            if !self.sdk_capabilities.get().reactions {
                return;
            }
            let remove = self.messages.get().iter().any(|message| {
                message.event_id == event
                    && message
                        .reactions
                        .iter()
                        .any(|reaction| reaction.key == key && reaction.mine)
            });
            let _ = self.commands.send(Command::SdkReact {
                chat_id: room.to_owned(),
                message_id: event.to_owned(),
                key,
                remove,
            });
            return;
        }
        let _ = self.commands.send(Command::React {
            room_id: room.to_owned(),
            event_id: event.to_owned(),
            shortcode: self.reaction_shortcode(room, &key),
            key,
            thread_root_event_id: thread.map(str::to_owned),
        });
    }

    pub fn active_room_profile_snapshot(&self) -> Option<sages_core::RoomProfile> {
        let room_id = self.active_room.get()?;
        self.room_profile_for(&room_id)
    }

    pub fn thread_snapshot(&self) -> Rc<Vec<MessageEvent>> {
        let live = self.thread_live_messages.get();
        let loaded = self.thread_messages.get();
        if let Some((cached_loaded, cached_live, result)) = &*self.thread_snapshot_cache.borrow()
            && Rc::ptr_eq(cached_loaded, &loaded)
            && Rc::ptr_eq(cached_live, &live)
        {
            return result.clone();
        }
        let root = self.thread_root_id.get();
        let mut seen = std::collections::HashSet::new();
        let mut merged = Vec::with_capacity(live.len() + 1);
        if let Some(message) = loaded
            .first()
            .or_else(|| live.iter().find(|m| Some(&m.event_id) == root.as_ref()))
        {
            merged.push(message.clone());
        }
        let first_reply = merged.len();
        for event in live.iter() {
            if Some(&event.event_id) == root.as_ref() || !seen.insert(&event.item_id) {
                continue;
            }
            let mut reply = event.clone();
            if reply.thread_root_event_id.is_none() {
                reply.thread_root_event_id = root.clone();
            }
            merged.push(reply);
        }
        merged[first_reply..].sort_by_key(|event| {
            let pending = event
                .txn_id
                .as_ref()
                .is_some_and(|id| !id.trim().is_empty());
            (pending, if pending { 0 } else { event.timestamp_ms })
        });
        let result = Rc::new(merged);
        *self.thread_snapshot_cache.borrow_mut() = Some((loaded, live, result.clone()));
        result
    }

    pub fn mark_on_close(&self) {
        if self.settings.get().auto_mark_read_trigger
            != crate::settings::AutoMarkReadTrigger::OnRoomClose
        {
            return;
        }
        match self.current_route() {
            Some(Route::Room { room_id, .. }) => self.mark_room_read(&room_id),
            Some(Route::Thread { .. }) => self.mark_thread_seen(),
            _ => {}
        }
    }

    pub fn thread_sent(&self, revision: u64) {
        if self.thread_revision.get() == revision
            && self.settings.get().auto_mark_read_trigger
                == crate::settings::AutoMarkReadTrigger::OnSend
        {
            self.mark_thread_seen();
        }
    }

    pub fn mark_thread_seen(&self) {
        let Some(root) = self.thread_root_id.get() else {
            return;
        };
        let messages = self.thread_snapshot();
        let Some(latest) = messages
            .iter()
            .filter(|m| {
                !m.event_id.trim().is_empty() && m.thread_root_event_id.as_ref() == Some(&root)
            })
            .max_by_key(|m| m.timestamp_ms)
        else {
            return;
        };
        if self
            .thread_read
            .borrow()
            .as_ref()
            .is_some_and(|(id, ts)| id == &latest.event_id || *ts > latest.timestamp_ms)
            || self.thread_marking.borrow().as_ref() == Some(&latest.event_id)
        {
            return;
        }
        self.mark_thread_read_at(&latest.event_id, latest.timestamp_ms);
    }

    pub fn mark_thread_read_at(&self, event_id: &str, timestamp_ms: u64) {
        let (Some(room_id), Some(root_event_id)) =
            (self.thread_room_id.get(), self.thread_root_id.get())
        else {
            return;
        };
        if let Some(account) = self.active_account.get() {
            let key = thread_read_key(&account, &room_id, &root_event_id);
            if self
                .settings
                .get()
                .thread_read_marks
                .get(&key)
                .copied()
                .unwrap_or_default()
                < timestamp_ms
            {
                self.update_settings(|settings| {
                    let marks = &mut settings.thread_read_marks;
                    marks.insert(key, timestamp_ms);
                    if marks.len() > 512
                        && let Some(oldest) = marks
                            .iter()
                            .min_by_key(|(_, ts)| **ts)
                            .map(|(k, _)| k.clone())
                    {
                        marks.remove(&oldest);
                    }
                });
            }
        }
        if self
            .commands
            .send(Command::MarkThreadReadAt {
                revision: self.thread_revision.get(),
                timestamp_ms,
                send_public_receipt: self.send_receipt_setting(&room_id),
                room_id,
                root_event_id,
                event_id: event_id.to_owned(),
            })
            .is_ok()
        {
            self.thread_marking.replace(Some(event_id.to_owned()));
        }
    }

    pub fn finish_thread_read(&self, event_id: String, timestamp_ms: u64, success: bool) {
        if self.thread_marking.borrow().as_ref() != Some(&event_id) {
            return;
        }
        self.thread_marking.take();
        if success {
            let previous = self.thread_read.borrow().as_ref().map_or(0, |(_, ts)| *ts);
            self.thread_read
                .replace(Some((event_id, previous.max(timestamp_ms))));
        }
    }

    pub fn load_thread_page(&self, count: u16) {
        let (Some(room), Some(root)) = (self.thread_room_id.get(), self.thread_root_id.get())
        else {
            return;
        };
        if !self.thread_has_more.get() || self.thread_page.pending() {
            return;
        }
        self.thread_page.start(self, room, Some(root), count);
    }

    fn clear_thread_messages(&self) {
        self.thread_revision
            .set(self.thread_revision.get().wrapping_add(1));
        self.thread_messages.set(Rc::new(Vec::new()));
        self.thread_live_messages.set(Rc::new(Vec::new()));
        self.thread_snapshot_cache.take();
        self.thread_read.take();
        self.thread_marking.take();
        self.thread_page.clear();
        self.thread_root_details.clear();
        self.thread_has_more.set(true);
        self.thread_error.set(None);
    }

    fn close_thread(&self) {
        if self.thread_root_id.get().is_none() {
            return;
        }
        let _ = self.commands.send(Command::CloseThread);
        self.persist_room_drafts();
        self.thread_room_id.set(None);
        self.thread_root_id.set(None);
        self.clear_thread_messages();
        self.thread_loading.set(false);
        self.composer_backup.take();
        self.reply_to.set(None);
        self.editing.set(None);
        self.message_actions.set(None);
        self.sticker_picker_open.set(false);
        self.message_text.set(
            self.active_room
                .get()
                .map(|room| self.room_draft(&room))
                .unwrap_or_default(),
        );
        if let Some(room) = self.active_room.get() {
            crate::components::scheduled::resume_edit(self, &room);
        }
    }

    pub fn open_thread(
        &self,
        room_id: String,
        root_event_id: String,
        room_name: String,
        focused_event_id: Option<String>,
    ) {
        self.mark_on_close();
        self.thread_room_id.set(Some(room_id.clone()));
        self.reload_image_packs(&room_id);
        self.thread_root_id.set(Some(root_event_id.clone()));
        self.persist_room_drafts();
        let _ = std::mem::take(&mut *self.composer_backup.borrow_mut());
        self.message_text
            .set(self.room_draft(&thread_draft_key(&room_id, &root_event_id)));
        self.scheduled_edit.set(None);
        self.schedule_action.set(None);
        self.reply_to.set(None);
        self.editing.set(None);
        self.retry_thread_load();
        let focused = focused_event_id;
        let mut stack = self.nav.get();
        stack.push(Route::Thread {
            room_id,
            root_event_id,
            room_name,
            focused_event_id: focused,
        });
        self.nav.set(stack);
    }

    pub fn retry_thread_load(&self) {
        let (Some(room_id), Some(root_event_id)) =
            (self.thread_room_id.get(), self.thread_root_id.get())
        else {
            return;
        };
        self.clear_thread_messages();
        self.thread_loading.set(true);
        if let Some(root) = self
            .messages
            .get()
            .iter()
            .find(|m| m.event_id == root_event_id && m.room_id == room_id)
        {
            self.thread_messages.set(Rc::new(vec![root.clone()]));
        }
        let room = room_id.clone();
        let root = root_event_id.clone();
        self.thread_root_details
            .start(self, move |client| async move {
                client.event_details(room, root).await
            });
        let _ = self.commands.send(Command::OpenThread {
            revision: self.thread_revision.get(),
            room_id,
            root_event_id,
        });
    }

    pub fn focus_room_event(&self, room_id: &str, event_id: Option<String>) {
        if self.active_room.get().as_deref() != Some(room_id) {
            self.open_room(room_id, event_id);
            return;
        }
        if matches!(self.current_route(), Some(Route::Thread { .. })) {
            self.mark_on_close();
        }
        self.close_thread();
        let mut stack = self.nav.get();
        if let Some(index) = stack.iter().rposition(|route| {
            matches!(route,
            Route::Room { room_id: id, .. } if id == room_id)
        }) {
            stack.truncate(index + 1);
            stack[index] = Route::Room {
                room_id: room_id.to_owned(),
                name: self.active_room_name.get(),
                event_id,
            };
            self.nav.set(stack);
        } else {
            self.open_room(room_id, event_id);
        }
    }

    pub fn open_room(&self, room_id: &str, event_id: Option<String>) {
        let name = self
            .rooms
            .get()
            .iter()
            .find(|room| room.room_id == room_id)
            .map(|room| room.name.clone())
            .unwrap_or_else(|| room_id.to_string());
        self.open_room_named(room_id, &name, event_id);
    }

    pub fn clear_share(&self) {
        self.share_text.set(String::new());
        self.share_query.set(String::new());
        self.share_selected_ids.set(Vec::new());
        self.attachments.set(Vec::new());
        self.attachment_busy.set(None);
    }

    /// Content shared from another app opens the full share receiver screen.
    pub fn receive_shared(&self, shared: crate::platform::SharedIntent) {
        if let Some(text) = shared.text.filter(|text| !text.trim().is_empty()) {
            let current = self.share_text.get();
            let next = if current.trim().is_empty() {
                text
            } else {
                format!("{current}\n{text}")
            };
            self.share_text.set(next);
        }
        for file in shared.files {
            let dir = self.data_dir.join("shared");
            if std::fs::create_dir_all(&dir).is_err() {
                continue;
            }
            #[cfg(not(target_family = "wasm"))]
            prune_shared_files(&dir);
            let safe: String = file
                .name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            // Unique per file: one batch shares a millisecond and a name.
            let path = dir.join(format!("{}-{safe}", uuid::Uuid::new_v4().simple()));
            if std::fs::write(&path, &file.bytes).is_ok()
                && let Some(mut attachment) = attachment_from_path(&path)
            {
                if !file.mime.is_empty() {
                    attachment.mime = file.mime;
                }
                self.add_attachment(attachment);
            }
        }
        let mut stack = self.nav.get();
        if !stack
            .iter()
            .any(|route| matches!(route, Route::ShareReceiver))
        {
            stack.push(Route::ShareReceiver);
            self.nav.set(stack);
        }
    }

    pub fn open_room_named(&self, room_id: &str, name: &str, event_id: Option<String>) {
        if self.active_room.get().as_deref() != Some(room_id)
            || matches!(self.current_route(), Some(Route::Thread { .. }))
        {
            self.mark_on_close();
        }
        self.close_thread();
        self.active_room_name.set(name.to_owned());
        self.persist_room_drafts();
        let _ = std::mem::take(&mut *self.composer_backup.borrow_mut());
        self.message_text.set(self.room_draft(room_id));
        self.scheduled_edit.set(None);
        self.viewer_event_id.set(None);
        self.sticker_picker_open.set(false);
        self.messages.set(Rc::new(Vec::new()));
        self.thread_unread.set(HashMap::new());
        self.active_room.set(Some(room_id.to_string()));
        self.reload_image_packs(room_id);
        self.active_room_profile.set(None);
        self.active_room_power_levels.set(None);
        let _ = self.commands.send(Command::LoadRoomProfile {
            room_id: room_id.to_string(),
        });
        self.typing_users.set(Vec::new());
        self.live_location.set(Vec::new());
        self.reply_to.set(None);
        self.editing.set(None);
        self.message_actions.set(None);
        self.schedule_action.set(None);
        self.room_search_open.set(false);
        self.message_info.set(None);
        self.clear_room_member();
        self.poll_editor.set(None);
        self.revealed_media.set(Default::default());
        self.read_receipts.set(None);
        self.pinned_ids.set(Vec::new());
        self.pinned_open.set(false);
        self.pinned_details.set(std::collections::HashMap::new());
        self.report_target.set(None);
        self.stop_voice_playback();
        self.seen_by_fetched.borrow_mut().clear();
        self.attachments.set(Vec::new());
        self.attachment_busy.set(None);
        self.attachment_progress.set(0.0);
        self.attachment_stage.set(AttachmentStage::Preparing);
        self.message_selection.set(false);
        self.selected_messages.set(Vec::new());
        self.pending_receipt.take();
        self.last_read
            .set(self.local_reads.borrow().get(room_id).cloned());
        crate::components::scheduled::resume_edit(self, room_id);
        let route = Route::Room {
            room_id: room_id.to_string(),
            name: name.to_owned(),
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
        self.chat_permissions.set(None);
        self.room_retention.set(None);
        self.reload_room_timeline(room_id);
        if self
            .active_account
            .get()
            .is_none_or(|account| self.protocol_for_account(&account) == ProtocolKind::Matrix)
        {
            let _ = self.commands.send(Command::LoadChatPermissions {
                room_id: room_id.to_owned(),
            });
            let _ = self.commands.send(Command::LoadPinned {
                room_id: room_id.to_string(),
            });
        }
    }

    pub fn reset_read_markers(&self) {
        self.room_timeline.take();
        self.read_request.clear();
        self.last_read.set(None);
        self.local_reads.borrow_mut().clear();
        self.pending_receipt.take();
    }

    pub fn refresh_read_markers(&self, room: &str) {
        if self.timeline_loading.get() || self.active_room.get().as_deref() != Some(room) {
            return;
        }
        let room = room.to_owned();
        self.read_request.start(self, move |core| async move {
            core.room_read_markers(&room).await
        });
    }

    pub fn finish_read_markers(&self) {
        if let Some(Ok(markers)) = self.read_request.take() {
            self.pending_receipt.replace(Some((*markers).clone()));
            self.resolve_read_markers();
        }
    }

    pub fn resolve_read_markers(&self) {
        if self.timeline_loading.get() {
            return;
        }
        let Some((receipt, fallback)) = self.pending_receipt.take() else {
            return;
        };
        let Some(room) = self.active_room.get() else {
            return;
        };
        let messages = self.messages.get();
        let known = |id: &str| messages.iter().any(|m| m.event_id == id);
        let resolved = receipt.event_id.as_deref().is_some_and(known);
        let local = self.local_reads.borrow().contains_key(&room);
        let absent = receipt.event_id.is_none() && fallback.is_none();
        if resolved || (!local && (absent || receipt.ts_ms.is_some_and(|ts| ts > 0))) {
            self.update_read_marker(receipt.clone());
        }
        if self
            .last_read
            .peek()
            .is_none_or(|marker| marker == OwnReceipt::default())
            && let Some(id) = fallback.as_deref().filter(|id| known(id))
        {
            self.update_read_marker(OwnReceipt {
                event_id: Some(id.to_owned()),
                ts_ms: None,
            });
        }
        if !resolved
            && (receipt.event_id.is_some() || fallback.as_deref().is_some_and(|id| !known(id)))
        {
            self.pending_receipt.replace(Some((receipt, fallback)));
        }
    }

    fn update_read_marker(&self, mut next: OwnReceipt) -> bool {
        let events = self.messages.get();
        let locate = |marker: &OwnReceipt| {
            marker
                .event_id
                .as_ref()
                .and_then(|id| events.iter().rposition(|m| &m.event_id == id))
        };
        let mut previous = self.last_read.peek().unwrap_or_default();
        let before = locate(&previous);
        let after = locate(&next);
        if let Some(index) = before {
            previous.ts_ms = Some(events[index].timestamp_ms);
        }
        if let Some(index) = after {
            next.ts_ms = Some(events[index].timestamp_ms);
        }
        let advances = match (before, after) {
            (Some(a), Some(b)) => b >= a,
            _ => {
                (after.is_some() || next.ts_ms.is_some_and(|ts| ts > 0))
                    && (previous.ts_ms.is_none()
                        || next.ts_ms > previous.ts_ms
                        || (next.ts_ms == previous.ts_ms && previous.event_id.is_none()))
            }
        };
        self.last_read
            .set_neq(Some(if advances { next } else { previous }));
        advances
    }

    pub fn record_read_marker(&self, room: &str, event_id: String, timestamp_ms: u64) {
        let marker = OwnReceipt {
            event_id: Some(event_id),
            ts_ms: Some(timestamp_ms),
        };
        if self.active_room.get().as_deref() == Some(room) {
            if !self.update_read_marker(marker.clone()) {
                return;
            }
        } else if self
            .local_reads
            .borrow()
            .get(room)
            .is_some_and(|m| m.ts_ms > marker.ts_ms)
        {
            return;
        }
        self.local_reads
            .borrow_mut()
            .insert(room.to_owned(), marker);
    }

    pub fn mark_room_read(&self, room_id: &str) {
        let last = if self.active_room.get().as_deref() == Some(room_id) {
            self.messages
                .get()
                .iter()
                .rev()
                .find(|m| {
                    !m.event_id.trim().is_empty()
                        && matches!(m.send_state, None | Some(sages_core::SendState::Sent))
                })
                .map(|m| (m.event_id.clone(), m.timestamp_ms))
        } else {
            None
        };
        if let Some((event_id, timestamp_ms)) = &last {
            self.record_read_marker(room_id, event_id.clone(), *timestamp_ms);
        }
        if let Some(account) = self.active_account.get()
            && self.protocol_for_account(&account) != ProtocolKind::Matrix
        {
            if let Some((event_id, _)) = last {
                let _ = self.commands.send(Command::SdkMarkRead {
                    chat_id: room_id.to_owned(),
                    message_id: event_id,
                });
            }
            return;
        }
        let _ = self.commands.send(Command::MarkRead {
            room_id: room_id.to_owned(),
            thread_root: None,
            send_public_receipt: self.send_receipt_setting(room_id),
            account: None,
        });
    }

    pub fn send_mark_read_at(&self, room_id: &str, event_id: &str, timestamp_ms: u64) {
        if let Some(account) = self.active_account.get()
            && self.protocol_for_account(&account) != ProtocolKind::Matrix
        {
            self.unread_retention_epoch
                .set(self.unread_retention_epoch.get() + 1);
            self.record_read_marker(room_id, event_id.to_owned(), timestamp_ms);
            let _ = self.commands.send(Command::SdkMarkRead {
                chat_id: room_id.to_owned(),
                message_id: event_id.to_owned(),
            });
            return;
        }
        let _ = self.commands.send(Command::MarkReadAt {
            room_id: room_id.to_owned(),
            event_id: event_id.to_owned(),
            timestamp_ms,
            send_public_receipt: self.send_receipt_setting(room_id),
        });
    }

    pub fn mark_room_unread(&self, room_id: &str) {
        let _ = self.commands.send(Command::MarkUnread {
            room_id: room_id.to_owned(),
        });
    }

    pub fn reload_room_timeline(&self, room_id: &str) {
        self.room_timeline.take();
        self.read_request.clear();
        self.pending_receipt.take();
        if let Some(account) = self.active_account.get()
            && self.protocol_for_account(&account) != ProtocolKind::Matrix
        {
            let revision = self.room_revision.get().wrapping_add(1);
            self.room_revision.set(revision);
            self.timeline_loading.set(true);
            self.timeline_error.set(None);
            let _ = self.commands.send(Command::SdkMessages {
                chat_id: room_id.to_string(),
                before: None,
            });
            return;
        }
        let revision = self.room_revision.get().wrapping_add(1);
        self.room_revision.set(revision);
        self.timeline_loading.set(true);
        self.timeline_error.set(None);
        let _ = self.commands.send(Command::LoadThreadUnread {
            room_id: room_id.to_owned(),
        });
        let _ = self.commands.send(Command::OpenRoom {
            revision,
            room_id: room_id.to_owned(),
        });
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
    pub fn toggle_voice(
        &self,
        event_id: &str,
        path: Option<&str>,
        attachment: Option<AttachmentInfo>,
    ) {
        if self.voice_playing.get().as_deref() == Some(event_id) {
            self.stop_voice_playback();
            return;
        }
        if let Some(path) = path {
            let _ = self.commands.send(Command::PlayVoice {
                event_id: event_id.to_string(),
                path: path.to_string(),
                speed: self.voice_speed_for(event_id),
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
            destination: AttachmentDownload::PlayVoice,
        });
    }

    pub fn voice_speed_for(&self, event_id: &str) -> f32 {
        self.voice_speeds
            .get()
            .get(event_id)
            .copied()
            .unwrap_or(1.0)
    }

    pub fn cycle_voice_speed(&self, event_id: &str) {
        let options = [1.0_f32, 1.5, 2.0];
        let current = self.voice_speed_for(event_id);
        let next = options
            .iter()
            .find(|value| **value > current + 0.01)
            .copied()
            .unwrap_or(options[0]);
        let mut speeds = self.voice_speeds.get().clone();
        speeds.insert(event_id.to_string(), next);
        self.voice_speeds.set(speeds);
        if self.voice_playing.get().as_deref() == Some(event_id) {
            let _ = self.commands.send(Command::SetVoiceSpeed(next));
        }
    }

    pub fn seek_voice(&self, event_id: &str, position_ms: u64) {
        if self.voice_playing.get().as_deref() == Some(event_id) {
            let _ = self.commands.send(Command::SeekVoice { position_ms });
        }
    }

    pub fn stop_voice_playback(&self) {
        if self.voice_playing.get().is_some() {
            let _ = self.commands.send(Command::StopVoice);
        }
        self.voice_playing.set(None);
        self.voice_position.set(0);
    }

    pub fn take_voice_pending_for(&self, key: &str) -> bool {
        let mut pending = self.voice_pending.borrow_mut();
        if pending.as_deref() == Some(key) {
            *pending = None;
            true
        } else {
            false
        }
    }
}

pub fn is_valid_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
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

fn saved_session_present(base: &Path, file: &accounts::AccountsFile) -> bool {
    let available = |account: &StoredAccount| {
        account.token_valid
            && sages_core::has_session_file(&accounts::account_store_dir(base, &account.id))
    };
    let active = file
        .active_id
        .as_ref()
        .and_then(|id| file.accounts.iter().find(|a| &a.id == id))
        .filter(|a| available(a))
        .map(|a| a.id.clone())
        .or_else(|| {
            file.accounts
                .iter()
                .filter(|a| available(a))
                .find(|a| Some(&a.id) != file.active_id.as_ref())
                .map(|a| a.id.clone())
        });
    let Some(active) = active else {
        return false;
    };
    let store_dir = accounts::account_store_dir(base, &active);
    sages_core::read_stored_session(&store_dir).is_some()
}

fn restore_default_homeserver(accounts_file: &accounts::AccountsFile) -> String {
    accounts_file
        .active_id
        .as_deref()
        .and_then(|id| accounts_file.accounts.iter().find(|a| a.id == id))
        .map(|account| {
            if account.homeserver.starts_with("http://") {
                return account.homeserver.clone();
            }
            account
                .user_id
                .split_once(':')
                .map(|(_, server)| server)
                .filter(|server| !server.is_empty())
                .unwrap_or(&account.homeserver)
                .to_owned()
        })
        .unwrap_or_else(|| "matrix.org".to_string())
}

#[cfg(not(target_family = "wasm"))]
fn spawn_background(
    notifications: Arc<crate::notifications::Notifications>,
    unread_total: Arc<std::sync::atomic::AtomicU64>,
    rx: Receiver<Command>,
    tx: EventSender,
    probe_generation: Arc<AtomicU64>,
    cmd_tx_holder: Sender<Command>,
    sdk_generation: Arc<AtomicU64>,
) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send(Event::LoginFailed(format!("failed to start runtime: {e}")));
                return;
            }
        };
        rt.block_on(background(
            notifications,
            unread_total,
            rx,
            tx,
            probe_generation,
            cmd_tx_holder,
            sdk_generation,
        ));
    });
}

#[cfg(target_family = "wasm")]
fn spawn_background(
    notifications: Arc<crate::notifications::Notifications>,
    unread_total: Arc<std::sync::atomic::AtomicU64>,
    rx: Receiver<Command>,
    tx: EventSender,
    probe_generation: Arc<AtomicU64>,
    cmd_tx_holder: Sender<Command>,
    sdk_generation: Arc<AtomicU64>,
) {
    wasm_bindgen_futures::spawn_local(background(
        notifications,
        unread_total,
        rx,
        tx,
        probe_generation,
        cmd_tx_holder,
        sdk_generation,
    ));
}

fn drain_protocol_events(
    sdk: &mut SagesSdk,
    tx: &EventSender,
    cmd_tx: &Sender<Command>,
    generation: &Arc<AtomicU64>,
) {
    let Some(stream) = sdk.events_mut() else {
        return;
    };
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        match stream.as_mut().poll_next(&mut cx) {
            std::task::Poll::Ready(Some(SdkEvent::Error { message, .. })) => {
                let _ = tx.send(Event::RoomActionFailed(message));
            }
            std::task::Poll::Ready(Some(SdkEvent::Disconnected { reason, .. })) => {
                if let Some(reason) = reason {
                    let _ = tx.send(Event::RoomActionFailed(reason));
                }
            }
            std::task::Poll::Ready(Some(SdkEvent::ChatsChanged { chats, .. })) => {
                let _ = tx.send(Event::SdkChatsReady {
                    generation: generation.load(Ordering::SeqCst),
                    chats,
                });
            }
            std::task::Poll::Ready(Some(SdkEvent::Timeline { chat_id, .. })) => {
                let _ = cmd_tx.send(Command::SdkMessages {
                    chat_id,
                    before: None,
                });
            }
            std::task::Poll::Ready(Some(_)) => {}
            std::task::Poll::Ready(None) | std::task::Poll::Pending => break,
        }
    }
}

fn start_forwarder<T>(
    rx: Receiver<T>,
    #[cfg(not(target_family = "wasm"))] map: impl Fn(T) -> Event + Send + 'static,
    #[cfg(target_family = "wasm")] map: impl Fn(T) -> Event + 'static,
    tx: EventSender,
    guard: SessionGuard,
) where
    T: Send + 'static,
{
    #[cfg(not(target_family = "wasm"))]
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
    #[cfg(target_family = "wasm")]
    {
        let _ = spawn_detached(async move {
            loop {
                match rx.try_recv() {
                    Ok(item) => {
                        if !guard.is_current() || tx.send(map(item)).is_err() {
                            break;
                        }
                    }
                    Err(crossbeam_channel::TryRecvError::Disconnected) => break,
                    Err(crossbeam_channel::TryRecvError::Empty) => {
                        matrix_sdk::sleep::sleep(Duration::from_millis(16)).await;
                    }
                }
            }
        });
    }
}

fn begin_session(generation: &Arc<AtomicU64>) -> SessionGuard {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    SessionGuard::new(generation.clone(), id)
}

async fn stop_matrix_session(
    session: &mut Option<(String, Arc<CoreClient>)>,
    session_guard: &mut Option<SessionGuard>,
    session_generation: &Arc<AtomicU64>,
) {
    session_generation.fetch_add(1, Ordering::SeqCst);
    *session_guard = None;
    if let Some((_, core)) = session.take()
        && let Some(svc) = core
            .sync_service
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .cloned()
    {
        let _ = svc.stop().await;
    }
}

fn start_sync_state(
    core: &Arc<CoreClient>,
    tx: &EventSender,
    guard: SessionGuard,
    unread_total: &std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    let unread_total = unread_total.clone();
    let inbox = VerificationInbox(tx.clone(), guard.clone());
    let client = core.clone();
    spawn_detached(async move { client.start_verification_inbox(&inbox).await });
    let core = core.clone();
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<SyncStateUpdate>();
    sages_core::driver::observe_send_queue(&core, upd_tx.clone(), guard.clone());
    let spawn_guard = guard.clone();
    let account_updates = upd_tx.clone();
    spawn_detached(async move {
        tokio::join!(
            run_sync_state(core.clone(), upd_tx, spawn_guard.clone()),
            sages_core::driver::run_account_data(core, account_updates, spawn_guard),
        );
    });
    start_forwarder(
        upd_rx,
        move |upd| match upd {
            SyncStateUpdate::State(state) => Event::SyncStateChanged(state),
            SyncStateUpdate::SendingPaused(guard) => Event::SendingPaused(guard),
            SyncStateUpdate::TotalUnread(count) => {
                unread_total.store(count, std::sync::atomic::Ordering::Relaxed);
                Event::TotalUnread(count)
            }
            SyncStateUpdate::InvitesBlocked(blocked) => Event::InvitesBlocked(blocked),
            SyncStateUpdate::MediaPreviews(mode) => Event::MediaPreviews(mode),
            SyncStateUpdate::ImagePacksChanged => Event::ImagePacksChanged,
        },
        tx.clone(),
        guard,
    );
}

fn start_room_list(
    core: &Arc<CoreClient>,
    account: String,
    store_dir: PathBuf,
    tx: &EventSender,
    guard: SessionGuard,
    notifications: &Arc<crate::notifications::Notifications>,
) {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<RoomListUpdate>();
    let core2 = core.clone();
    let spawn_guard = guard.clone();
    spawn_detached(async move {
        run_room_list(core2, store_dir, upd_tx, spawn_guard, &ROOM_LIST_PAGINATION).await;
    });
    let previous: std::sync::Arc<std::sync::Mutex<Vec<sages_core::RoomListEntry>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let notify = notifications.clone();
    let notify_core = core.clone();
    start_forwarder(
        upd_rx,
        move |upd| {
            let reset = matches!(upd, RoomListUpdate::Reset(_));
            let items = match upd {
                RoomListUpdate::Cached(items) | RoomListUpdate::Reset(items) => items,
                RoomListUpdate::Error(msg) => return Event::RoomListFailed(msg),
            };
            let mut prev = previous.lock().unwrap_or_else(|e| e.into_inner());
            crate::notifications::rooms_changed_background(
                &notify,
                &notify_core,
                &account,
                &prev,
                &items,
            );
            *prev = items.clone();
            if reset {
                Event::RoomsReset(items)
            } else {
                Event::RoomsCached(items)
            }
        },
        tx.clone(),
        guard,
    );
}

fn start_room_observers(
    core: &Arc<CoreClient>,
    room_id: String,
    tx: &EventSender,
    guard: SessionGuard,
) -> DetachedHandle {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<LiveLocationUpdate>();
    let (policy_tx, policy_rx) = crossbeam_channel::unbounded();
    let core2 = core.clone();
    let forward_guard = guard.clone();
    let receipt_guard = guard.clone();
    let policy_room = room_id.clone();
    let receive_room = room_id.clone();
    let task = spawn_detached(async move {
        tokio::join!(
            sages_core::driver::run_live_location(core2.clone(), room_id, upd_tx, guard.clone()),
            sages_core::driver::run_room_receipts(
                core2.clone(),
                &policy_room,
                policy_tx.clone(),
                guard.clone()
            ),
            sages_core::driver::run_room_policy(core2, &policy_room, policy_tx, guard),
        );
    });
    start_forwarder(
        upd_rx,
        |upd| Event::LiveLocationShares {
            room_id: upd.room_id,
            shares: upd.shares,
        },
        tx.clone(),
        forward_guard.clone(),
    );
    start_forwarder(
        policy_rx,
        move |update| match update {
            sages_core::driver::RoomPolicyUpdate::Permissions(permissions) => {
                Event::ChatPermissionsReady(permissions)
            }
            sages_core::driver::RoomPolicyUpdate::Retention(max_lifetime_ms) => {
                Event::RoomRetention {
                    room_id: receive_room.clone(),
                    max_lifetime_ms,
                }
            }
            sages_core::driver::RoomPolicyUpdate::ReadMarkersChanged => Event::ReadMarkersChanged {
                room_id: receive_room.clone(),
                guard: receipt_guard.clone(),
            },
        },
        tx.clone(),
        forward_guard,
    );
    task
}

fn start_typing(
    core: &Arc<CoreClient>,
    room_id: String,
    tx: &EventSender,
    guard: SessionGuard,
) -> DetachedHandle {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<TypingUpdate>();
    let core2 = core.clone();
    let spawn_guard = guard.clone();
    let task = spawn_detached(async move {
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
    task
}

fn start_timeline(
    core: &Arc<CoreClient>,
    revision: u64,
    room_id: String,
    tx: &EventSender,
    guard: SessionGuard,
) -> DetachedHandle {
    let (upd_tx, upd_rx) = crossbeam_channel::unbounded::<TimelineUpdate>();
    let core2 = core.clone();
    let spawn_guard = guard.clone();
    let error_room = room_id.clone();
    let task = spawn_detached(async move {
        run_timeline(core2, room_id, upd_tx, spawn_guard).await;
    });
    start_forwarder(
        upd_rx,
        move |upd| match upd {
            TimelineUpdate::Diff(room_id, diff) => Event::TimelineDiff {
                revision,
                room_id,
                diff,
            },
            TimelineUpdate::Error(msg) => Event::TimelineFailed {
                revision,
                room_id: error_room.clone(),
                message: msg,
            },
        },
        tx.clone(),
        guard,
    );
    task
}

async fn open_core(
    homeserver: &str,
    base: &Path,
    account_id: Option<&str>,
) -> Result<(Arc<CoreClient>, PathBuf), String> {
    let base_str = base.to_string_lossy();
    let share_history = account_id.and_then(|id| {
        accounts::load_accounts(base)
            .accounts
            .into_iter()
            .find(|account| account.id == id)
            .map(|account| account.share_history_on_invite)
    });
    sages_core::open_account(
        homeserver,
        base_str.as_ref(),
        account_id,
        None,
        share_history,
    )
    .await
    .map(|open| (open.core, open.store_dir))
    .map_err(|e| format!("{e}"))
}

fn finish_login_account(
    base: &Path,
    account_id: &str,
    core: &Arc<CoreClient>,
    store_dir: &Path,
    tx: &EventSender,
    generation: &Arc<AtomicU64>,
    unread_total: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    notifications: &Arc<crate::notifications::Notifications>,
) -> (Arc<CoreClient>, SessionGuard) {
    let user_id = core
        .sdk
        .user_id()
        .map(|u| u.to_string())
        .unwrap_or_default();
    let resolved_hs = core.sdk.homeserver().to_string();
    let now_ms = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let mut file = accounts::load_accounts(base);
    let previous = file
        .accounts
        .iter()
        .find(|account| account.user_id == user_id);
    let share_history_on_invite = previous.is_none_or(|account| account.share_history_on_invite);
    let room_privacy = previous
        .map(|account| account.room_privacy.clone())
        .unwrap_or_default();
    file.accounts.retain(|a| a.user_id != user_id);
    file.accounts.push(StoredAccount {
        id: account_id.to_string(),
        user_id: user_id.clone(),
        homeserver: resolved_hs,
        protocol: ProtocolKind::Matrix,
        added_at_ms: now_ms,
        share_history_on_invite,
        room_privacy,
        token_valid: true,
    });
    file.active_id = Some(account_id.to_string());
    accounts::save_accounts(base, &file);

    let guard = begin_session(generation);
    sages_core::spawn_session_supervision(
        core.clone(),
        store_dir.to_path_buf(),
        generation.clone(),
    );
    let _ = tx.send(Event::Connected {
        user_id: user_id.clone(),
        restored: false,
    });
    start_sync_state(core, tx, guard.clone(), unread_total);
    start_room_list(
        core,
        account_id.to_owned(),
        store_dir.to_path_buf(),
        tx,
        guard.clone(),
        notifications,
    );
    spawn_server_scheduled(account_id.to_owned(), core.clone(), guard.clone(), 0, tx);
    let c = core.clone();
    spawn_detached(async move { c.ensure_sync_active().await });
    (core.clone(), guard)
}

fn is_transient_network_error(e: &str) -> bool {
    let e = e.to_ascii_lowercase();
    [
        "dns",
        "connect",
        "timeout",
        "timed out",
        "temporarily",
        "network",
        "eof",
        "tls",
        "handshake",
        "connection refused",
        "connection reset",
        "broken pipe",
        "unreachable",
    ]
    .iter()
    .any(|needle| e.contains(needle))
}

fn spawn_server_scheduled(
    account: String,
    core: Arc<CoreClient>,
    guard: SessionGuard,
    revision: u64,
    tx: &EventSender,
) {
    let tx = tx.clone();
    spawn_detached(async move {
        if let Ok(infos) = core.list_delayed_events().await
            && guard.is_current()
        {
            let _ = tx.send(Event::ServerScheduled {
                account,
                guard,
                revision,
                infos,
            });
        }
    });
}

async fn restore_active(
    base: &Path,
    tx: &EventSender,
    generation: &Arc<AtomicU64>,
    report_expired: bool,
    unread_total: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    notifications: &Arc<crate::notifications::Notifications>,
    preferred_id: Option<&str>,
    update_default: bool,
) -> Option<(String, Arc<CoreClient>, SessionGuard)> {
    #[cfg(target_family = "wasm")]
    if let Some(callback) = crate::platform::take_oauth_callback()
        && let Ok(url) = url::Url::parse(&callback)
    {
        let origin = url.origin().ascii_serialization();
        let account_id = accounts::new_account_id();
        if let Ok((core, store_dir)) = open_core(&origin, base, Some(&account_id)).await
            && sages_core::finish_oauth_callback(
                &core,
                url,
                Some(sages_core::default_device_display_name()),
            )
            .await
            .is_ok()
        {
            sages_core::post_login_setup(&core, &store_dir).await;
            let (core, guard) = finish_login_account(
                base,
                &account_id,
                &core,
                &store_dir,
                tx,
                generation,
                unread_total,
                notifications,
            );
            return Some((account_id, core, guard));
        }
        log::warn!("stored OAuth callback could not be adopted; continuing with saved sessions");
    }
    accounts::migrate_legacy(base);
    accounts::adopt_orphan_sessions(base);
    let file = accounts::load_accounts(base);
    let available = |account: &StoredAccount| {
        account.token_valid
            && sages_core::has_session_file(&accounts::account_store_dir(base, &account.id))
    };
    let active = match preferred_id {
        Some(id) => file.accounts.iter().find(|a| a.id == id).and_then(|a| {
            if available(a) {
                Some(a.id.clone())
            } else {
                log::warn!("no session file for account {id}");
                None
            }
        }),
        None => {
            let stored_active = file
                .active_id
                .as_ref()
                .and_then(|id| file.accounts.iter().find(|a| &a.id == id));
            stored_active
                .filter(|a| available(a))
                .map(|a| a.id.clone())
                .or_else(|| {
                    file.accounts
                        .iter()
                        .filter(|a| available(a))
                        .find(|a| Some(&a.id) != file.active_id.as_ref())
                        .map(|a| a.id.clone())
                })
        }
    }?;
    let file = {
        let mut file = file;
        if update_default && file.active_id.as_deref() != Some(active.as_str()) {
            file.active_id = Some(active.clone());
            accounts::save_accounts(base, &file);
        }
        file
    };
    let store_dir = accounts::account_store_dir(base, &active);
    let stored = sages_core::read_stored_session(&store_dir)?;
    if !file.accounts.iter().any(|a| a.id == active) {
        let mut file = file;
        file.accounts.push(StoredAccount {
            id: active.clone(),
            user_id: stored.user_id.clone(),
            homeserver: stored.homeserver.clone(),
            protocol: ProtocolKind::Matrix,
            added_at_ms: 0,
            share_history_on_invite: true,
            room_privacy: std::collections::HashMap::new(),
            token_valid: true,
        });
        accounts::save_accounts(base, &file);
    }
    let mut attempt = 0u32;
    loop {
        match open_core(&stored.homeserver, base, Some(&active)).await {
            Ok((core, store_dir)) => match sages_core::restore_session(&core, &store_dir).await {
                sages_core::RestoreOutcome::Restored { user_id } => {
                    let mut file = accounts::load_accounts(base);
                    if let Some(account) = file.accounts.iter_mut().find(|a| a.id == active)
                        && !account.token_valid
                    {
                        account.token_valid = true;
                        accounts::save_accounts(base, &file);
                    }
                    let guard = begin_session(generation);
                    sages_core::spawn_session_supervision(
                        core.clone(),
                        store_dir.clone(),
                        generation.clone(),
                    );
                    let _ = tx.send(Event::Connected {
                        user_id,
                        restored: true,
                    });
                    start_sync_state(&core, tx, guard.clone(), unread_total);
                    start_room_list(
                        &core,
                        active.clone(),
                        store_dir,
                        tx,
                        guard.clone(),
                        notifications,
                    );
                    spawn_server_scheduled(active.clone(), core.clone(), guard.clone(), 0, tx);
                    let sync_core = core.clone();
                    spawn_detached(async move {
                        sync_core.ensure_sync_active().await;
                    });
                    break Some((active, core, guard));
                }
                sages_core::RestoreOutcome::NoSession => break None,
                sages_core::RestoreOutcome::Invalidated { message: _ } => {
                    let mut file = accounts::load_accounts(base);
                    if let Some(account) = file.accounts.iter_mut().find(|a| a.id == active) {
                        account.token_valid = false;
                    }
                    accounts::save_accounts(base, &file);
                    if report_expired {
                        let _ = tx.send(Event::SessionExpired {
                            account_id: active.clone(),
                        });
                    }
                    break None;
                }
            },
            Err(e) => {
                if attempt >= 7 || !is_transient_network_error(&e) {
                    let _ = tx.send(Event::LoginFailed(format!("session restore failed: {e}")));
                    break None;
                }
                attempt += 1;
                let delay_ms = (1000u64 << attempt.min(5)).min(30_000);
                log::warn!(
                    "session restore attempt {attempt} failed ({e}); retrying in {delay_ms}ms"
                );
                matrix_sdk::sleep::sleep(Duration::from_millis(delay_ms)).await;
            }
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
    tx: &EventSender,
    generation: &Arc<AtomicU64>,
    unread_total: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    notifications: &Arc<crate::notifications::Notifications>,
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
        PasswordLoginKind::Username => sages_core::PasswordLoginKind::Username,
        PasswordLoginKind::Email => sages_core::PasswordLoginKind::Email,
        PasswordLoginKind::Phone => sages_core::PasswordLoginKind::Phone,
    };
    let result = sages_core::password_login(
        &core,
        core_kind,
        identifier.trim(),
        Some(country.trim()),
        &password,
        None,
    )
    .await;

    match result {
        Ok(()) => {
            sages_core::post_login_setup(&core, &store_dir).await;
            let (core, guard) = finish_login_account(
                base,
                &account_id,
                &core,
                &store_dir,
                tx,
                generation,
                unread_total,
                notifications,
            );
            Some((account_id, core, guard))
        }
        Err(e) => {
            let _ = tx.send(Event::LoginFailed(format!("login failed: {e}")));
            None
        }
    }
}

#[cfg(target_family = "wasm")]
async fn login_oauth_web(core: &CoreClient) -> Result<(), sages_core::FfiError> {
    let (redirect, origin) =
        crate::platform::current_page_url().map_err(sages_core::FfiError::Msg)?;
    let redirect_url =
        url::Url::parse(&redirect).map_err(|error| sages_core::FfiError::Msg(error.to_string()))?;
    let (auth_url, _state) = match sages_core::oauth_browser_url(core, redirect_url).await {
        Ok(pair) => pair,
        Err(error) => {
            return Err(error);
        }
    };
    #[cfg(target_family = "wasm")]
    crate::platform::clear_oauth_callback();
    let callback = crate::platform::oauth_popup_wait(&auth_url, &origin)
        .await
        .map_err(sages_core::FfiError::Msg)?;
    let callback_url =
        url::Url::parse(&callback).map_err(|error| sages_core::FfiError::Msg(error.to_string()))?;
    sages_core::finish_oauth_callback(
        core,
        callback_url,
        Some(sages_core::default_device_display_name()),
    )
    .await
}

async fn login_in_browser(
    homeserver: String,
    method: BrowserLogin,
    base: &Path,
) -> Result<(String, Arc<CoreClient>, PathBuf), String> {
    let account_id = accounts::new_account_id();
    let (core, store_dir) = open_core(&homeserver, base, Some(&account_id))
        .await
        .map_err(|error| format!("could not connect: {error}"))?;
    #[cfg(target_os = "android")]
    let result = crate::platform::sign_in(&core, method).await;
    #[cfg(target_family = "wasm")]
    let result = match method {
        BrowserLogin::Sso => {
            sages_core::login_sso_loopback(&core, |url: String| crate::platform::open_url(&url))
                .await
        }
        BrowserLogin::OAuth => login_oauth_web(&core).await,
    };
    #[cfg(all(not(target_os = "android"), not(target_family = "wasm")))]
    let result = {
        let open_url = |url: String| crate::platform::open_url(&url);
        match method {
            BrowserLogin::Sso => sages_core::login_sso_loopback(&core, open_url).await,
            BrowserLogin::OAuth => {
                sages_core::login_oauth_loopback(
                    &core,
                    Some(sages_core::default_device_display_name()),
                    open_url,
                )
                .await
            }
        }
    };
    let name = match method {
        BrowserLogin::Sso => "SSO",
        BrowserLogin::OAuth => "OAuth",
    };
    result.map_err(|error| format!("{name} sign-in failed: {error}"))?;
    Ok((account_id, core, store_dir))
}

/// One search page. Room-scoped searches ask that room once (the SDK pages
/// internally); a global search walks the joined rooms one page per room,
/// newest hit first, the way the old paging source did.
async fn write_wallpaper(
    core: &Arc<CoreClient>,
    event_type: &str,
    config: &WallpaperConfig,
) -> Result<(), String> {
    let encoded = serde_json::to_string(&config.clamped()).map_err(|e| e.to_string())?;
    core.set_account_data(event_type.to_string(), encoded)
        .await
        .map_err(|e| e.to_string())
}

async fn write_wallpaper_rooms(
    core: &Arc<CoreClient>,
    rooms: &std::collections::HashMap<String, WallpaperConfig>,
) -> Result<(), String> {
    let encoded = serde_json::to_string(rooms).map_err(|e| e.to_string())?;
    core.set_account_data(WALLPAPER_ROOMS_EVENT_TYPE.to_string(), encoded)
        .await
        .map_err(|e| e.to_string())
}

async fn protocol_search_page(
    backend: sages_protocol::BackendRef,
    my_user_id: String,
    capabilities: sages_protocol::Capabilities,
    query: String,
    room_id: Option<String>,
    generation: u64,
    tx: EventSender,
) {
    let empty = |tx: &EventSender, query: &str| {
        let _ = tx.send(Event::SearchResults {
            query: query.to_owned(),
            generation,
            hits: Vec::new(),
            append: false,
            next_offset: None,
        });
    };
    if !capabilities.search {
        empty(&tx, &query);
        return;
    }
    let Some(search) = backend.as_search_chats() else {
        empty(&tx, &query);
        return;
    };
    let chat_ids: Vec<String> = match room_id {
        Some(room_id) => vec![room_id],
        None => match backend.chats().await {
            Ok(chats) => chats.into_iter().map(|chat| chat.id).collect(),
            Err(_) => Vec::new(),
        },
    };
    let mut hits = Vec::new();
    for chat_id in chat_ids {
        let Ok(messages) = search.search_messages(&chat_id, &query, 20).await else {
            continue;
        };
        for message in messages {
            hits.push(sages_core::SearchHit {
                room_id: chat_id.clone(),
                event_id: message.id,
                sender: message.sender,
                body: message.body,
                timestamp_ms: message.timestamp_ms,
                mentions_me: message
                    .mentions
                    .users
                    .iter()
                    .any(|user| user == &my_user_id),
            });
        }
    }
    hits.sort_by(|a, b| {
        b.mentions_me
            .cmp(&a.mentions_me)
            .then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms))
    });
    let _ = tx.send(Event::SearchResults {
        query,
        generation,
        hits,
        append: false,
        next_offset: None,
    });
}

async fn search_page(
    core: Arc<CoreClient>,
    query: String,
    room_id: Option<String>,
    generation: u64,
    offset: u32,
    tx: EventSender,
) {
    if let Some(room_id) = room_id {
        match core.search_room(room_id, query.clone(), 20, None).await {
            Ok(page) => {
                let mut hits = page.hits;
                hits.sort_by(|a, b| {
                    b.mentions_me
                        .cmp(&a.mentions_me)
                        .then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms))
                });
                let _ = tx.send(Event::SearchResults {
                    query,
                    generation,
                    hits,
                    append: false,
                    next_offset: None,
                });
            }
            Err(e) => {
                let _ = tx.send(Event::SearchFailed {
                    generation,
                    message: format!("{e}"),
                });
            }
        }
        return;
    }

    let rooms: Vec<String> = core.rooms().await.into_iter().map(|room| room.id).collect();
    let index = offset as usize;
    let Some(room_id) = rooms.get(index).cloned() else {
        let _ = tx.send(Event::SearchResults {
            query,
            generation,
            hits: Vec::new(),
            append: offset > 0,
            next_offset: None,
        });
        return;
    };

    match core.search_room(room_id, query.clone(), 20, None).await {
        Ok(page) => {
            let mut hits = page.hits;
            hits.sort_by(|a, b| {
                b.mentions_me
                    .cmp(&a.mentions_me)
                    .then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms))
            });
            let _ = tx.send(Event::SearchResults {
                query,
                generation,
                hits,
                append: offset > 0,
                next_offset: (index + 1 < rooms.len()).then_some(index as u32 + 1),
            });
        }
        Err(_) => {
            let _ = tx.send(Event::SearchResults {
                query,
                generation,
                hits: Vec::new(),
                append: offset > 0,
                next_offset: (index + 1 < rooms.len()).then_some(index as u32 + 1),
            });
        }
    }
}

#[cfg(feature = "calls")]
async fn open_room_call(
    core: &CoreClient,
    room_id: &str,
    room_name: String,
    intent: sages_core::ElementCallIntent,
    progress: Option<tokio::sync::watch::Sender<sages_call::ConnectingPhase>>,
) -> Result<ActiveCall, String> {
    #[cfg(target_os = "android")]
    crate::platform::call_media::initialize()?;
    let room = core
        .require_room(room_id)
        .map_err(|error| error.to_string())?;
    let voice_only = matches!(
        intent,
        sages_core::ElementCallIntent::StartCallVoiceDm
            | sages_core::ElementCallIntent::JoinExistingVoiceDm
    );
    let (intent, mut request) = if room.has_active_room_call() {
        (
            if voice_only {
                sages_call::CallIntent::JoinExistingVoiceDm
            } else {
                sages_call::CallIntent::JoinExisting
            },
            sages_call::StartRequest::join_existing(),
        )
    } else if voice_only {
        (
            sages_call::CallIntent::StartCallVoiceDm,
            sages_call::StartRequest::start_call_voice_dm(),
        )
    } else {
        (
            sages_call::CallIntent::StartCall,
            sages_call::StartRequest::start_call(),
        )
    };
    request.progress = progress;
    let runtime = tokio::runtime::Handle::current();
    let output = Arc::new(crate::call_capture::CpalAudioSink::new());
    let handle = sages_call::open_call(
        runtime.clone(),
        sages_call::matrixrtc::CallTarget::new(room),
        intent,
        request,
        output.clone(),
    )
    .await
    .map_err(|error| error.to_string())?;
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    let capture = crate::call_capture::start(handle.clone(), !voice_only)
        .inspect_err(|error| log::warn!("call capture: {error}"))
        .ok();
    Ok(ActiveCall {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        share: crate::desktop_share::DesktopShare::new(handle.clone(), runtime.clone()),
        handle,
        room_id: room_id.to_owned(),
        room_name,
        voice_only,
        runtime,
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        capture,
        #[cfg(target_os = "android")]
        capture: None,
        output,
    })
}

fn ensure_location_coordinator(
    slot: &mut Option<Arc<crate::location::LocationCoordinator>>,
    core: &Arc<CoreClient>,
    tx: &EventSender,
    base: &std::path::Path,
    min_distance_m: f64,
) -> Arc<crate::location::LocationCoordinator> {
    let stale = slot.as_ref().is_some_and(|current| !current.core_is(core));
    if slot.is_none() || stale {
        let user = core
            .sdk
            .user_id()
            .map(|u| u.to_string())
            .unwrap_or_default();
        let safe: String = user
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '@') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let persist_name = if safe.is_empty() {
            "live_location_shares.json".to_string()
        } else {
            format!("live_location_shares_{safe}.json")
        };
        let coordinator = Arc::new(crate::location::LocationCoordinator::new(
            core.clone(),
            tx.clone(),
            base.join(persist_name),
            min_distance_m,
        ));
        *slot = Some(coordinator.clone());
        let recover = coordinator.clone();
        spawn_detached(async move {
            recover.recover().await;
        });
    }
    slot.as_ref().expect("coordinator just set").clone()
}

#[derive(Clone)]
struct VoiceControl {
    state: Arc<std::sync::Mutex<VoiceControlState>>,
}

struct VoiceControlState {
    stop: bool,
    speed: f32,
    seek_ms: Option<u64>,
}

impl VoiceControl {
    fn new(speed: f32) -> Self {
        Self {
            state: Arc::new(std::sync::Mutex::new(VoiceControlState {
                stop: false,
                speed,
                seek_ms: None,
            })),
        }
    }

    fn stop(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.stop = true;
        }
    }

    fn set_speed(&self, speed: f32) {
        if let Ok(mut state) = self.state.lock() {
            state.speed = speed;
        }
    }

    fn seek(&self, position_ms: u64) {
        if let Ok(mut state) = self.state.lock() {
            state.seek_ms = Some(position_ms);
        }
    }

    fn snapshot(&self) -> (bool, f32, Option<u64>) {
        match self.state.lock() {
            Ok(mut state) => (state.stop, state.speed, state.seek_ms.take()),
            Err(_) => (true, 1.0, None),
        }
    }
}

fn time_stretch(samples: &[f32], channels: usize, sample_rate: u32, speed: f32) -> Vec<f32> {
    let channels = channels.max(1);
    let in_frames = samples.len() / channels;
    if in_frames == 0 || speed <= 0.0 || (speed - 1.0).abs() < 1e-4 {
        return samples.to_vec();
    }
    let win: usize = if sample_rate >= 44100 { 2048 } else { 1024 };
    let synth_hop = win / 2;
    let out_frames = ((in_frames as f32 / speed).round() as usize).max(1);
    let mut out = vec![0.0f32; out_frames * channels];
    let mut window_sum = vec![0.0f32; out_frames * channels];
    let hann: Vec<f32> = (0..win)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / win as f32).cos())
        .collect();
    let mono: Vec<f32> = (0..in_frames)
        .map(|f| {
            samples[f * channels..(f + 1) * channels]
                .iter()
                .sum::<f32>()
                / channels as f32
        })
        .collect();
    let place =
        |out: &mut [f32], sums: &mut [f32], out_pos: usize, in_pos: usize, windowed: bool| {
            for t in 0..win {
                let o = out_pos + t;
                if o >= out_frames || in_pos + t >= in_frames {
                    break;
                }
                let w = if windowed { hann[t] } else { 1.0 };
                for ch in 0..channels {
                    let v = samples[(in_pos + t) * channels + ch];
                    out[o * channels + ch] += v * w;
                    sums[o * channels + ch] += w;
                }
            }
        };
    let first_win = win.min(in_frames).min(out_frames);
    for t in 0..first_win {
        for ch in 0..channels {
            out[t * channels + ch] = samples[t * channels + ch];
            window_sum[t * channels + ch] = 1.0;
        }
    }
    let mut prev_start: i64 = 0;
    let mut out_pos = synth_hop;
    while out_pos + win <= out_frames {
        let ideal = (out_pos as f32 * speed).round() as i64;
        let natural = prev_start + synth_hop as i64;
        let max_start = (in_frames - win) as i64;
        let lo = (ideal - synth_hop as i64 / 2).clamp(0, max_start);
        let hi = (ideal + synth_hop as i64 / 2).clamp(lo, max_start);
        let overlap = synth_hop;
        let mut best = ideal.clamp(0, (in_frames - win) as i64);
        let mut best_err = f32::MAX;
        let mut cand = lo;
        while cand <= hi {
            let mut err = 0.0f32;
            for t in 0..overlap {
                let a = mono[(cand as usize + t).min(in_frames - 1)];
                let b = mono[(natural + t as i64).clamp(0, in_frames as i64 - 1) as usize];
                let d = a - b;
                err += d * d;
            }
            if err < best_err {
                best_err = err;
                best = cand;
            }
            cand += 1;
        }
        place(&mut out, &mut window_sum, out_pos, best as usize, true);
        prev_start = best;
        out_pos += synth_hop;
    }
    for f in 0..out_frames {
        for ch in 0..channels {
            let idx = f * channels + ch;
            if window_sum[idx] > 1e-3 {
                out[idx] /= window_sum[idx].max(0.3);
            } else {
                let src = ((f as f32 * speed) as usize).min(in_frames - 1);
                out[idx] = samples[src * channels + ch];
            }
        }
    }
    out
}

fn stretched_buffer(
    source: &[f32],
    channels: usize,
    rate: u32,
    speed: f32,
    offset_ms: u64,
) -> rodio::buffer::SamplesBuffer {
    let channels_nz =
        std::num::NonZeroU16::new(channels as u16).unwrap_or(std::num::NonZeroU16::MIN);
    let rate_nz = std::num::NonZeroU32::new(rate).unwrap_or(std::num::NonZeroU32::MIN);
    let src_frame = (offset_ms as f64 / 1000.0 * rate as f64).round() as usize;
    let start_frame = (src_frame as f64 / speed.max(0.05) as f64).round() as usize;
    if (speed - 1.0).abs() < 1e-4 {
        let skip = (start_frame * channels).min(source.len());
        return rodio::buffer::SamplesBuffer::new(channels_nz, rate_nz, source[skip..].to_vec());
    }
    let stretched = time_stretch(source, channels, rate, speed);
    let skip = (start_frame * channels).min(stretched.len());
    rodio::buffer::SamplesBuffer::new(channels_nz, rate_nz, stretched[skip..].to_vec())
}

#[cfg(test)]
mod voice_stretch_tests {
    use super::time_stretch;

    fn sine(frames: usize, hz: f32, rate: u32) -> Vec<f32> {
        (0..frames)
            .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    fn zero_crossings(samples: &[f32]) -> usize {
        samples.windows(2).filter(|w| w[0] * w[1] < 0.0).count()
    }

    #[test]
    fn stretch_preserves_pitch_and_duration_ratio() {
        let rate = 48000u32;
        let input = sine(rate as usize, 440.0, rate);
        let base_crossings = zero_crossings(&input);
        for speed in [0.5f32, 1.5, 2.0] {
            let out = time_stretch(&input, 1, rate, speed);
            let expected_len = input.len() as f32 / speed;
            assert!(
                (out.len() as f32 - expected_len).abs() < expected_len * 0.02,
                "speed {speed} len {} expected {expected_len}",
                out.len()
            );
            let scaled_crossings = zero_crossings(&out) as f32 * speed;
            assert!(
                (scaled_crossings - base_crossings as f32).abs() < base_crossings as f32 * 0.08,
                "speed {speed} crossings {} expected ~{base_crossings}",
                scaled_crossings
            );
        }
    }

    #[test]
    fn stretch_identity_at_unity() {
        let input = sine(4800, 220.0, 48000);
        assert_eq!(time_stretch(&input, 1, 48000, 1.0), input);
    }
}

async fn background(
    notifications: Arc<crate::notifications::Notifications>,
    unread_total: Arc<std::sync::atomic::AtomicU64>,
    rx: Receiver<Command>,
    tx: EventSender,
    probe_generation: Arc<AtomicU64>,
    cmd_tx_holder: Sender<Command>,
    sdk_generation: Arc<AtomicU64>,
) {
    let base = base_store_dir();
    let session_generation = Arc::new(AtomicU64::new(0));
    let mut sdk = SagesSdk::new();
    let mut restored = restore_active(
        &base,
        &tx,
        &session_generation,
        false,
        &unread_total,
        &notifications,
        None,
        true,
    )
    .await;
    if restored.is_none() {
        let accounts_file = accounts::load_accounts(&base);
        let mut candidates: Vec<_> = accounts_file
            .accounts
            .iter()
            .filter(|a| a.protocol != ProtocolKind::Matrix && a.token_valid)
            .collect();
        candidates.sort_by_key(|a| Some(&a.id) != accounts_file.active_id.as_ref());
        let mut protocol_restored: Option<(String, String, ProtocolKind, Capabilities)> = None;
        for account in candidates {
            let dir = accounts::account_store_dir(&base, &account.id);
            sdk.register_account(SdkAccount {
                id: account.id.clone(),
                protocol: account.protocol.clone(),
                user_id: account.user_id.clone(),
                store_dir: dir,
            });
            if let Ok(session) = sdk.switch_to(&account.id).await {
                protocol_restored = Some((
                    account.id.clone(),
                    session.account.user_id.clone(),
                    session.account.protocol.clone(),
                    session.capabilities,
                ));
                break;
            }
        }
        if let Some((account_id, user_id, protocol, capabilities)) = protocol_restored {
            sdk_generation.fetch_add(1, Ordering::SeqCst);
            let _ = tx.send(Event::AccountFocused {
                account_id,
                user_id,
                protocol,
                capabilities: Some(capabilities),
                route: None,
                persist_default: true,
            });
            let _ = cmd_tx_holder.send(Command::SdkChats);
        } else {
            let matrix_fallback = accounts_file
                .accounts
                .iter()
                .find(|a| a.protocol == ProtocolKind::Matrix && a.token_valid)
                .map(|a| a.id.clone());
            restored = if let Some(id) = matrix_fallback {
                restore_active(
                    &base,
                    &tx,
                    &session_generation,
                    false,
                    &unread_total,
                    &notifications,
                    Some(&id),
                    true,
                )
                .await
            } else {
                None
            };
            if restored.is_none() {
                let _ = tx.send(Event::SignInRequired);
            }
        }
    }
    let mut session_guard: Option<SessionGuard> = restored.as_ref().map(|(_, _, g)| g.clone());
    let mut session: Option<(String, Arc<CoreClient>)> = restored.map(|(id, core, _)| (id, core));
    let mut thread_task: Option<DetachedHandle> = None;
    let mut room_observers_task: Option<DetachedHandle> = None;
    let mut timeline_tasks: Option<(DetachedHandle, DetachedHandle)> = None;
    let mut typing_timeouts = std::collections::HashMap::<String, DetachedHandle>::new();
    let mut qr_session: Option<(
        String,
        QrLoginSession,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    )> = None;
    let mut voice_control: Option<VoiceControl> = None;
    let mut location_coordinator: Option<Arc<crate::location::LocationCoordinator>> = None;
    let mut live_min_distance_m = if cfg!(target_os = "android") {
        10.0
    } else {
        0.0
    };
    let active_downloads: Arc<Mutex<HashMap<String, Vec<AttachmentDownload>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut registration = None;
    loop {
        let cmd = loop {
            match rx.try_recv() {
                Ok(cmd) => break Some(cmd),
                Err(crossbeam_channel::TryRecvError::Disconnected) => break None,
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    drain_protocol_events(&mut sdk, &tx, &cmd_tx_holder, &sdk_generation);
                    matrix_sdk::sleep::sleep(Duration::from_millis(16)).await;
                }
            }
        };
        let Some(cmd) = cmd else { break };
        drain_protocol_events(&mut sdk, &tx, &cmd_tx_holder, &sdk_generation);
        match cmd {
            #[cfg(feature = "calls")]
            Command::StartCall {
                room_id,
                room_name,
                attempt,
                intent,
            } => {
                let (Some((_, core)), Some(guard)) = (&session, &session_guard) else {
                    let _ = tx.send(Event::CallStarted {
                        attempt,
                        result: Err("You are offline".into()),
                    });
                    continue;
                };
                let (core, guard, tx) = (core.clone(), guard.clone(), tx.clone());
                spawn_detached(async move {
                    let (phase_tx, mut phase_rx) =
                        tokio::sync::watch::channel(sages_call::ConnectingPhase::Preparing);
                    let progress_tx = tx.clone();
                    let progress_task = spawn_detached(async move {
                        while phase_rx.changed().await.is_ok() {
                            let phase = *phase_rx.borrow();
                            if progress_tx
                                .send(Event::CallProgress { attempt, phase })
                                .is_err()
                            {
                                break;
                            }
                        }
                    });
                    let result =
                        open_room_call(&core, &room_id, room_name, intent, Some(phase_tx)).await;
                    progress_task.abort();
                    if !guard.is_current() {
                        return;
                    }
                    let state = result.as_ref().ok().map(|call| call.handle.subscribe());
                    if tx.send(Event::CallStarted { attempt, result }).is_err() {
                        return;
                    }
                    if let Some(mut state) = state {
                        let _ = state
                            .wait_for(|snapshot| {
                                matches!(
                                    snapshot.connection,
                                    sages_call::ConnectionState::Idle
                                        | sages_call::ConnectionState::Ended
                                )
                            })
                            .await;
                        let _ = tx.send(Event::CallEnded(attempt));
                    }
                });
            }
            Command::DeclineRinging { room_id, account } => {
                if let Some(account) = account
                    && session.as_ref().is_some_and(|(id, _)| id != &account)
                {
                    let _ = cmd_tx_holder.send(Command::SwitchAccount {
                        account_id: account,
                        persist_default: false,
                        route: None,
                    });
                }
                let _ = tx.send(Event::DeclineRinging(room_id));
            }
            Command::DeclineCall { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    spawn_detached(async move {
                        if let Err(error) = core.decline_call(room_id, event_id).await {
                            log::error!("decline call failed: {error}");
                        }
                    });
                }
            }
            Command::SharedIntent(shared) => {
                let _ = tx.send(Event::SharedIntent(shared));
            }
            Command::OpenMatrixLink(link) => {
                use crate::matrix_links::{MatrixLink, RoomLink};
                if let Some(account_id) = link.account().map(str::to_owned) {
                    let current = session
                        .as_ref()
                        .map(|(id, _)| id.clone())
                        .or_else(|| sdk.session().map(|s| s.account.id.clone()));
                    if current.as_deref() != Some(&account_id) {
                        let route = match &link {
                            MatrixLink::Room(room) => Some(if let Some(thread) = &room.thread_id {
                                Route::Thread {
                                    room_id: room.target.clone(),
                                    root_event_id: thread.clone(),
                                    room_name: room.target.clone(),
                                    focused_event_id: room.event_id.clone(),
                                }
                            } else {
                                Route::Room {
                                    room_id: room.target.clone(),
                                    name: room.target.clone(),
                                    event_id: room.event_id.clone(),
                                }
                            }),
                            MatrixLink::User(_) => None,
                        };
                        let _ = cmd_tx_holder.send(Command::SwitchAccount {
                            account_id,
                            persist_default: false,
                            route,
                        });
                        continue;
                    }
                }
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let (core, guard, tx) = (core.clone(), guard.clone(), tx.clone());
                    spawn_detached(async move {
                        let event = match link {
                            MatrixLink::Room(link) => {
                                let joined = core
                                    .resolve_room_id(link.target.clone())
                                    .await
                                    .ok()
                                    .flatten()
                                    .filter(|id| core.has_joined_room(id));
                                Event::MatrixLinkReady { link, joined }
                            }
                            MatrixLink::User(user) => match core.ensure_dm(user).await {
                                Ok(id) => Event::MatrixLinkReady {
                                    link: RoomLink::room(id.clone()),
                                    joined: Some(id),
                                },
                                Err(error) => Event::RoomActionFailed(error.to_string()),
                            },
                        };
                        if guard.is_current() {
                            let _ = tx.send(event);
                        }
                    });
                }
            }
            Command::Verify {
                user,
                device,
                incoming,
            } => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let (core, guard, tx) = (core.clone(), guard.clone(), tx.clone());
                    let is_incoming = incoming.is_some();
                    spawn_detached(async move {
                        let incoming_flow = incoming.clone().unwrap_or_default();
                        let result = core
                            .verify_peer(user.clone(), device.clone(), incoming, |flow, phase| {
                                if guard.is_current() {
                                    let _ = tx.send(Event::Verification(Verification {
                                        user: user.clone(),
                                        device: device.clone(),
                                        flow: flow.to_owned(),
                                        phase: Some(phase),
                                        incoming: is_incoming,
                                    }));
                                }
                            })
                            .await;
                        if guard.is_current()
                            && let Err(e) = result
                        {
                            let message = e.to_string();
                            let message = if message.trim().is_empty() {
                                crate::l10n::text("verification_failed_to_start")
                            } else {
                                message
                            };
                            let _ = tx.send(Event::Verification(Verification {
                                user: user.clone(),
                                device: device.clone(),
                                flow: incoming_flow,
                                phase: Some(sages_core::VerifEvent::Error { message }),
                                incoming: is_incoming,
                            }));
                        }
                    });
                } else {
                    let _ = tx.send(Event::Verification(Verification {
                        user: user.clone(),
                        device: device.clone(),
                        flow: incoming.clone().unwrap_or_default(),
                        phase: Some(sages_core::VerifEvent::Error {
                            message: crate::l10n::text("verification_service_unavailable"),
                        }),
                        incoming: incoming.is_some(),
                    }));
                }
            }
            Command::RespondSas {
                user,
                flow,
                matches,
                action,
            } => {
                if let Some((_, core)) = &session {
                    let (core, tx) = (core.clone(), tx.clone());
                    spawn_detached(async move {
                        let ok = match action {
                            "accept" => core.accept_verification_request(flow, Some(user)).await,
                            "confirm" => core.confirm_sas(flow, Some(user)).await,
                            _ => core.cancel_verification(flow, Some(user)).await,
                        };
                        let _ = matches;
                        if !ok {
                            let _ =
                                tx.send(Event::RoomActionFailed(crate::l10n::text(match action {
                                    "accept" => "accept_failed",
                                    "confirm" => "confirm_failed",
                                    _ => "cancel_failed",
                                })));
                        }
                    });
                }
            }
            Command::SessionJob(job) => job(session.as_ref().map(|(_, core)| core.clone())),
            Command::OpenScheduledRoom { room_id, fallback } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx = tx.clone();
                    spawn_detached(async move {
                        let name = core
                            .room_profile(room_id.clone())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|profile| {
                                (!profile.name.trim().is_empty()).then_some(profile.name)
                            })
                            .unwrap_or(fallback);
                        let _ = tx.send(Event::ScheduledRoomOpened { room_id, name });
                    });
                }
            }
            Command::Scheduled(operation) => {
                let guard = session_guard.clone();
                let core = session
                    .as_ref()
                    .filter(|(account, _)| {
                        account == &operation.account
                            && guard.as_ref().is_some_and(SessionGuard::is_current)
                    })
                    .map(|(_, core)| core.clone());
                let tx = tx.clone();
                spawn_detached(async move {
                    let outcome = operation.execute(core.as_deref()).await;
                    let _ = tx.send(Event::ScheduledFinished(guard, operation, outcome));
                });
            }
            Command::RefreshServerScheduled { account, revision } => {
                if let (Some((id, core)), Some(guard)) = (&session, &session_guard)
                    && id == &account
                    && guard.is_current()
                {
                    spawn_server_scheduled(account, core.clone(), guard.clone(), revision, &tx);
                }
            }
            Command::SetInviteBlocking(blocked) => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let (core, guard, tx) = (core.clone(), guard.clone(), tx.clone());
                    spawn_detached(async move {
                        let result = core.set_invite_blocked(blocked).await;
                        if guard.is_current() {
                            let _ = tx.send(match result {
                                Ok(()) => Event::InvitesBlocked(blocked),
                                Err(error) => Event::RoomActionFailed(error.to_string()),
                            });
                        }
                    });
                }
            }
            Command::SetAutoDownloadRules { rules } => {
                if let Some((_, core)) = &session {
                    core.auto_download.set_rules(rules);
                }
            }
            Command::SetAutoDownloadNetwork { metered, roaming } => {
                if let Some((_, core)) = &session {
                    core.auto_download.set_network(metered, roaming);
                }
            }
            Command::SetMediaPreviews(mode) => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let (core, guard, tx) = (core.clone(), guard.clone(), tx.clone());
                    spawn_detached(async move {
                        let result = core.set_media_preview_config(mode).await;
                        if guard.is_current() {
                            let _ = tx.send(match result {
                                Ok(()) => Event::MediaPreviews(mode),
                                Err(error) => Event::RoomActionFailed(error.to_string()),
                            });
                        }
                    });
                }
            }
            Command::RequestLocalNetworkPermission => {
                let tx2 = tx.clone();
                spawn_detached(async move {
                    #[cfg(not(target_family = "wasm"))]
                    let granted = tokio::task::spawn_blocking(
                        crate::platform::request_local_network_permission_blocking,
                    )
                    .await
                    .unwrap_or(false);
                    #[cfg(target_family = "wasm")]
                    let granted = true;
                    let _ = tx2.send(Event::LocalNetworkPermissionResult(granted));
                });
            }
            Command::ProbeHomeserver {
                homeserver,
                generation,
            } => {
                let tx2 = tx.clone();
                let base2 = base.clone();
                let probe_generation2 = probe_generation.clone();
                spawn_detached(async move {
                    matrix_sdk::sleep::sleep(Duration::from_millis(600)).await;
                    if probe_generation2.load(Ordering::SeqCst) != generation {
                        return;
                    }
                    if crate::platform::should_request_local_network_permission(&homeserver) {
                        let _ = tx2.send(Event::LocalNetworkGate { homeserver });
                        return;
                    }
                    let _ = tx2.send(Event::HomeserverProbeStarted(generation));
                    let result = sages_core::probe_homeserver(
                        &homeserver,
                        base2.to_string_lossy().as_ref(),
                        None,
                    )
                    .await;
                    if probe_generation2.load(Ordering::SeqCst) != generation {
                        return;
                    }
                    let details = result
                        .map_err(|error| log::warn!("homeserver discovery failed: {error}"))
                        .ok();
                    let _ = tx2.send(Event::HomeserverProbeFinished(generation, details));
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
                    homeserver,
                    kind,
                    identifier,
                    country,
                    password,
                    &base,
                    &tx,
                    &session_generation,
                    &unread_total,
                    &notifications,
                )
                .await;
                if let Some((id, core, guard)) = result {
                    session_guard = Some(guard);
                    session = Some((id, core));
                }
            }
            Command::LoginInBrowser {
                homeserver,
                method,
                mut cancelled,
                attempt,
                browser_generation,
            } => {
                let base = base.clone();
                let commands = cmd_tx_holder.clone();
                spawn_detached(async move {
                    let result = tokio::select! {
                        biased;
                        _ = &mut cancelled => {
                            log::info!("browser sign-in cancelled");
                            return;
                        }
                        result = async {
                            let (id, core, store_dir) = login_in_browser(homeserver, method, &base).await?;
                            sages_core::post_login_setup(&core, &store_dir).await;
                            Ok((id, core, store_dir))
                        } => result,
                    };
                    let _ = commands.send(Command::FinishBrowserLogin {
                        attempt,
                        browser_generation,
                        result,
                    });
                });
            }
            Command::FinishBrowserLogin {
                attempt,
                browser_generation,
                result,
            } => {
                if browser_generation.load(Ordering::SeqCst) != attempt {
                    continue;
                }
                match result {
                    Ok((id, core, store_dir)) => {
                        let (core, guard) = finish_login_account(
                            &base,
                            &id,
                            &core,
                            &store_dir,
                            &tx,
                            &session_generation,
                            &unread_total,
                            &notifications,
                        );
                        session_guard = Some(guard);
                        session = Some((id, core));
                    }
                    Err(message) => {
                        let _ = tx.send(Event::BrowserLoginFailed { attempt, message });
                    }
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
                            Some(sages_core::default_device_display_name()),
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
                                let qr_done =
                                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                                let unread_total_qr = unread_total.clone();
                                let notifications_qr = notifications.clone();
                                #[cfg(not(target_family = "wasm"))]
                                let qr_done_native = qr_done.clone();
                                #[cfg(not(target_family = "wasm"))]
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
                                                let _ = tx2
                                                    .send(Event::QrWaitingForToken { user_code });
                                            }
                                            QrLoginEvent::SyncingSecrets => {
                                                let _ = tx2.send(Event::QrSyncingSecrets);
                                            }
                                            QrLoginEvent::Done => {
                                                if core2.sdk.user_id().is_none() {
                                                    let _ = tx2.send(Event::QrFailed(
                                                        crate::l10n::text(
                                                            "qr_login_failed_no_user_id",
                                                        ),
                                                    ));
                                                    let _ = cmd_tx_qr.send(Command::QrFinished {
                                                        discard: true,
                                                    });
                                                    continue;
                                                }
                                                let (core, guard) = finish_login_account(
                                                    &base2,
                                                    &account_id2,
                                                    &core2,
                                                    &store_dir2,
                                                    &tx2,
                                                    &session_generation_qr,
                                                    &unread_total_qr,
                                                    &notifications_qr,
                                                );
                                                qr_done_native.store(true, Ordering::SeqCst);
                                                let _ = cmd_tx_qr.send(Command::SessionReady {
                                                    id: account_id2.clone(),
                                                    core,
                                                    guard,
                                                });
                                                let _ = cmd_tx_qr
                                                    .send(Command::QrFinished { discard: false });
                                            }
                                            QrLoginEvent::Error { message } => {
                                                let _ = tx2.send(Event::QrFailed(message));
                                                let _ = cmd_tx_qr
                                                    .send(Command::QrFinished { discard: true });
                                            }
                                        }
                                    }
                                });
                                #[cfg(target_family = "wasm")]
                                let qr_done_wasm = qr_done.clone();
                                #[cfg(target_family = "wasm")]
                                {
                                    let _ = spawn_detached(async move {
                                        loop {
                                            match qr_rx.try_recv() {
                                                Ok(evt) => match evt {
                                                    QrLoginEvent::Ready(matrix) => {
                                                        let _ = tx2.send(Event::QrReady(matrix));
                                                    }
                                                    QrLoginEvent::Scanned => {
                                                        let _ = tx2.send(Event::QrScanned);
                                                    }
                                                    QrLoginEvent::WaitingForToken { user_code } => {
                                                        let _ =
                                                            tx2.send(Event::QrWaitingForToken {
                                                                user_code,
                                                            });
                                                    }
                                                    QrLoginEvent::SyncingSecrets => {
                                                        let _ = tx2.send(Event::QrSyncingSecrets);
                                                    }
                                                    QrLoginEvent::Done => {
                                                        if core2.sdk.user_id().is_none() {
                                                            let _ = tx2.send(Event::QrFailed(
                                                                crate::l10n::text(
                                                                    "qr_login_failed_no_user_id",
                                                                ),
                                                            ));
                                                            let _ = cmd_tx_qr.send(
                                                                Command::QrFinished {
                                                                    discard: true,
                                                                },
                                                            );
                                                            continue;
                                                        }
                                                        let (core, guard) = finish_login_account(
                                                            &base2,
                                                            &account_id2,
                                                            &core2,
                                                            &store_dir2,
                                                            &tx2,
                                                            &session_generation_qr,
                                                            &unread_total_qr,
                                                            &notifications_qr,
                                                        );
                                                        qr_done_wasm.store(true, Ordering::SeqCst);
                                                        let _ =
                                                            cmd_tx_qr.send(Command::SessionReady {
                                                                id: account_id2.clone(),
                                                                core,
                                                                guard,
                                                            });
                                                        let _ =
                                                            cmd_tx_qr.send(Command::QrFinished {
                                                                discard: false,
                                                            });
                                                    }
                                                    QrLoginEvent::Error { message } => {
                                                        let _ = tx2.send(Event::QrFailed(message));
                                                        let _ =
                                                            cmd_tx_qr.send(Command::QrFinished {
                                                                discard: true,
                                                            });
                                                    }
                                                },
                                                Err(
                                                    crossbeam_channel::TryRecvError::Disconnected,
                                                ) => {
                                                    break;
                                                }
                                                Err(crossbeam_channel::TryRecvError::Empty) => {
                                                    matrix_sdk::sleep::sleep(
                                                        Duration::from_millis(16),
                                                    )
                                                    .await;
                                                }
                                            }
                                        }
                                    });
                                }
                                qr_session = Some((account_id, qr, qr_done));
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
                if let Some((account_id, qr, done)) = qr_session.take() {
                    if qr.cancel().await && !done.load(Ordering::SeqCst) {
                        let _ = remove_account_data(&base, &account_id);
                    }
                }
            }
            Command::QrFinished { discard } => {
                if let Some((account_id, _, done)) = qr_session.take() {
                    if discard && !done.load(Ordering::SeqCst) {
                        let _ = remove_account_data(&base, &account_id);
                    }
                }
            }
            Command::SubmitQrCheckCode { code } => {
                if let Some((_, qr, _)) = &qr_session {
                    if let Err(e) = qr.submit_check_code(code).await {
                        let _ = tx.send(Event::QrFailed(format!("{e}")));
                    }
                } else {
                    let _ = tx.send(Event::QrFailed(
                        "QR login is not waiting for a check code".to_string(),
                    ));
                }
            }
            Command::MarkRead {
                room_id,
                thread_root,
                send_public_receipt,
                account,
            } => {
                if let Some(account) = account
                    && session.as_ref().is_some_and(|(id, _)| id != &account)
                {
                    let _ = cmd_tx_holder.send(Command::SwitchAccount {
                        account_id: account,
                        persist_default: false,
                        route: None,
                    });
                    continue;
                }
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let result = if let Some(root) = thread_root {
                            core.mark_thread_read(room_id.clone(), root, send_public_receipt)
                                .await
                        } else {
                            core.mark_read(room_id.clone(), send_public_receipt).await
                        };
                        if let Err(e) = result {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::MarkReadAt {
                room_id,
                event_id,
                timestamp_ms,
                send_public_receipt,
            } => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let core = core.clone();
                    let tx = tx.clone();
                    let guard = guard.clone();
                    spawn_detached(async move {
                        let result = core
                            .mark_fully_read_at(
                                room_id.clone(),
                                event_id.clone(),
                                send_public_receipt,
                            )
                            .await;
                        if guard.is_current() {
                            let _ = tx.send(match result {
                                Ok(()) => Event::MarkedReadAt {
                                    room_id,
                                    guard,
                                    event_id,
                                    timestamp_ms,
                                },
                                Err(error) => Event::RoomActionFailed(error.to_string()),
                            });
                        }
                    });
                }
            }
            Command::MarkUnread { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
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
                    spawn_detached(async move {
                        match core.set_room_favourite(room_id.clone(), value).await {
                            Ok(()) => {
                                if value {
                                    let _ = core.set_room_low_priority(room_id, false).await;
                                }
                                let _ = tx2.send(Event::FavouriteSet { value });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::RoomTagFailed {
                                    message: format!("{e}"),
                                    favourite: true,
                                });
                            }
                        }
                    });
                }
            }
            Command::SetRoomLowPriority { room_id, value } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.set_room_low_priority(room_id.clone(), value).await {
                            Ok(()) => {
                                if value {
                                    let _ = core.set_room_favourite(room_id, false).await;
                                }
                                let _ = tx2.send(Event::LowPrioritySet { value });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::RoomTagFailed {
                                    message: format!("{e}"),
                                    favourite: false,
                                });
                            }
                        }
                    });
                }
            }
            Command::SetRoomMuted { room_id, muted } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let mode = if muted {
                            sages_core::FfiRoomNotificationMode::Mute
                        } else {
                            sages_core::FfiRoomNotificationMode::AllMessages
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
                    spawn_detached(async move {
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
                    spawn_detached(async move {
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
                    spawn_detached(async move {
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
                    spawn_detached(async move {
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
                    let sync_core = core.clone();
                    spawn_detached(async move {
                        sync_core.ensure_sync_active().await;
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
                    spawn_detached(async move {
                        matrix_sdk::sleep::sleep(Duration::from_millis(400)).await;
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
                space_id,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core
                            .create_room(name, topic, invitees, is_public, room_alias)
                            .await
                        {
                            Ok(room_id) => {
                                let added_to_space = if let Some(space_id) = &space_id {
                                    match core
                                        .space_add_child(
                                            space_id.clone(),
                                            room_id.clone(),
                                            None,
                                            None,
                                        )
                                        .await
                                    {
                                        Ok(()) => true,
                                        Err(e) => {
                                            let _ = tx2.send(Event::RoomCreateFailed {
                                                message: format!("{e}"),
                                                in_space: true,
                                            });
                                            return;
                                        }
                                    }
                                } else {
                                    false
                                };
                                let _ = tx2.send(Event::RoomCreated {
                                    room_id,
                                    added_to_space,
                                });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::RoomCreateFailed {
                                    message: format!("{e}"),
                                    in_space: space_id.is_some(),
                                });
                            }
                        }
                    });
                }
            }
            Command::FetchRoomMeta { room_ids } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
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
            Command::OpenRoom { revision, room_id } => {
                if let Some((timeline, typing)) = timeline_tasks.take() {
                    timeline.abort();
                    typing.abort();
                }
                if let Some(task) = room_observers_task.take() {
                    task.abort();
                }
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let timeline =
                        start_timeline(core, revision, room_id.clone(), &tx, guard.clone());
                    let typing = start_typing(core, room_id.clone(), &tx, guard.clone());
                    room_observers_task =
                        Some(start_room_observers(core, room_id, &tx, guard.clone()));
                    timeline_tasks = Some((timeline, typing));
                } else {
                    let _ = tx.send(Event::TimelineFailed {
                        revision,
                        room_id,
                        message: crate::l10n::text("no_connection"),
                    });
                }
            }
            Command::LoadChatPermissions { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx = tx.clone();
                    spawn_detached(async move {
                        if let Ok(state) = core.room_action_state(room_id).await {
                            let _ = tx.send(Event::ChatPermissionsReady(state));
                        }
                    });
                }
            }
            Command::LocalThumbnail { key, path } => {
                let tx = tx.clone();
                let guard = session_guard.clone();
                #[cfg(not(target_family = "wasm"))]
                tokio::task::spawn_blocking(move || {
                    let event = match local_thumbnail(&path.to_string_lossy()) {
                        Some(bytes) => {
                            let raster = sretch::tgs::prepare(&bytes, 256, false).1;
                            Event::ImageLoaded {
                                guard,
                                key,
                                bytes,
                                source: None,
                                raster,
                            }
                        }
                        None => Event::ImageFailed {
                            guard,
                            key,
                            not_found: false,
                        },
                    };
                    let _ = tx.send(event);
                });
                #[cfg(target_family = "wasm")]
                {
                    let _ = spawn_detached(async move {
                        let event = match image::load_from_memory(&path.bytes)
                            .ok()
                            .and_then(thumbnail_png)
                        {
                            Some(bytes) => {
                                let raster = sretch::tgs::prepare(&bytes, 256, false).1;
                                Event::ImageLoaded {
                                    guard,
                                    key,
                                    bytes,
                                    source: None,
                                    raster,
                                }
                            }
                            None => Event::ImageFailed {
                                guard,
                                key,
                                not_found: false,
                            },
                        };
                        let _ = tx.send(event);
                    });
                }
            }
            Command::LoadImage {
                key,
                source,
                animate,
            } => {
                if let (Some((account_id, core)), Some(guard)) = (&session, &session_guard) {
                    let guard = guard.clone();
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let cache_dir =
                        accounts::account_store_dir(&base, account_id).join("image_cache");
                    spawn_detached(async move {
                        if !guard.is_current() {
                            return;
                        }
                        let cache = ImageCache::new(cache_dir, IMAGE_DISK_CACHE_BYTES);
                        for delay in RETRY_DELAYS_MS {
                            if delay > 0 {
                                matrix_sdk::sleep::sleep(Duration::from_millis(delay)).await;
                            }
                            if !guard.is_current() {
                                return;
                            }
                            let result = cache
                                .load(&key, async {
                                    if let Some(encrypted) = &source.encrypted {
                                        core.encrypted_media_bytes(encrypted).await
                                    } else if source.as_file {
                                        core.media_bytes(&source.mxc).await
                                    } else {
                                        match core
                                            .media_thumbnail_bytes(
                                                &source.mxc,
                                                source.max_px,
                                                source.max_px,
                                                false,
                                            )
                                            .await
                                        {
                                            Ok(bytes) => Ok(bytes),
                                            Err(_) => core.media_bytes(&source.mxc).await,
                                        }
                                    }
                                })
                                .await;
                            match result {
                                Ok(bytes) => {
                                    let _ =
                                        tx2.send(loaded_media(guard, key, source, bytes, animate));
                                    return;
                                }
                                Err(error) => {
                                    let not_found =
                                        matches!(error, sages_core::FfiError::MediaNotFound);
                                    if !not_found && delay < 1500 {
                                        continue;
                                    }
                                    log::warn!("image load failed for {key}: {error}");
                                    let _ = tx2.send(Event::ImageFailed {
                                        guard: Some(guard),
                                        key,
                                        not_found,
                                    });
                                    return;
                                }
                            }
                        }
                    });
                } else {
                    let _ = tx.send(Event::ImageFailed {
                        guard: None,
                        key,
                        not_found: false,
                    });
                }
            }
            Command::SendMessage {
                room_id,
                body,
                thread_root,
                account,
            } => {
                if let Some(account) = account
                    && session.as_ref().is_some_and(|(id, _)| id != &account)
                {
                    let _ = cmd_tx_holder.send(Command::SwitchAccount {
                        account_id: account,
                        persist_default: false,
                        route: None,
                    });
                    continue;
                }
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    spawn_detached(async move {
                        let result = if let Some(root) = thread_root {
                            core.send_thread_text(room_id, root, body, None, None, None)
                                .await
                        } else {
                            core.send_message(room_id, body, None).await
                        };
                        if let Err(e) = result {
                            log::error!("send failed: {e}");
                        }
                    });
                }
            }
            Command::React {
                room_id,
                event_id,
                key,
                shortcode,
                thread_root_event_id,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if !key.starts_with("mxc://")
                            && core.record_emoji_use(key.clone()).await.is_ok()
                        {
                            let _ = tx2.send(Event::RecentEmojiChanged);
                        }
                        if let Err(e) = core
                            .react(room_id, event_id, key, shortcode, thread_root_event_id)
                            .await
                        {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::RedactEvent { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core.redact(room_id, event_id, None).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::RedactEvents { room_id, event_ids } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let total = event_ids.len() as u64;
                        let mut ok = 0u64;
                        for event_id in &event_ids {
                            if core
                                .redact(room_id.clone(), event_id.clone(), None)
                                .await
                                .is_ok()
                            {
                                ok += 1;
                            }
                        }
                        let _ = tx2.send(Event::RedactBatchFinished { ok, total });
                    });
                }
            }
            Command::EditMessage {
                room_id,
                event_id,
                body,
                formatted_body,
                is_caption,
                is_emote,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let result = if is_caption {
                            core.edit_caption(
                                room_id,
                                event_id,
                                (!body.is_empty()).then_some(body),
                                formatted_body,
                            )
                            .await
                        } else {
                            core.edit(room_id, event_id, body, formatted_body, is_emote)
                                .await
                        };
                        match result {
                            Ok(()) => {
                                let _ = tx2.send(Event::MessageEdited { is_caption });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::EditFailed {
                                    message: format!("{e}"),
                                });
                            }
                        }
                    });
                }
            }
            Command::SendReply {
                room_id,
                body,
                formatted_body,
                reply_to_event_id,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core
                            .reply(room_id, reply_to_event_id, body, formatted_body)
                            .await
                        {
                            log::error!("reply send failed: {e}");
                            let _ = tx2.send(Event::SendFailed {
                                message: format!("{e}"),
                                reply: true,
                            });
                        }
                    });
                }
            }
            Command::SendMarkdownMessage {
                room_id,
                body,
                formatted_body,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core.send_message(room_id, body, formatted_body).await {
                            log::error!("send failed: {e}");
                            let _ = tx2.send(Event::SendFailed {
                                message: format!("{e}"),
                                reply: false,
                            });
                        }
                    });
                }
            }
            Command::ShareLiveLocation {
                room_id,
                duration_minutes,
            } => {
                if let Some((_, core)) = &session {
                    let coordinator = ensure_location_coordinator(
                        &mut location_coordinator,
                        core,
                        &tx,
                        &base,
                        live_min_distance_m,
                    );
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(error) =
                            coordinator.start_share(&room_id, duration_minutes).await
                        {
                            let _ = tx2.send(Event::LiveLocationShareError(error));
                        }
                    });
                }
            }
            Command::StopLiveLocation { room_id } => {
                if let Some((_, core)) = &session {
                    let coordinator = ensure_location_coordinator(
                        &mut location_coordinator,
                        core,
                        &tx,
                        &base,
                        live_min_distance_m,
                    );
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        coordinator.stop_share(&room_id).await;
                        let _ = tx2.send(Event::LiveLocationStopped);
                    });
                }
            }
            Command::SendPickedLocation { room_id, lat, lon } => {
                if let Some((_, core)) = &session {
                    let coordinator = ensure_location_coordinator(
                        &mut location_coordinator,
                        core,
                        &tx,
                        &base,
                        live_min_distance_m,
                    );
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match coordinator.send_picked_location(&room_id, lat, lon).await {
                            Ok(()) => {
                                let _ = tx2.send(Event::StaticLocationShared);
                            }
                            Err(error) => {
                                let _ = tx2.send(Event::LiveLocationShareError(error));
                            }
                        }
                    });
                } else {
                    let _ = tx.send(Event::LiveLocationShareError(crate::l10n::text(
                        "no_connection",
                    )));
                }
            }
            Command::RequestCurrentLocation => {
                if let Some((_, core)) = &session {
                    let coordinator = ensure_location_coordinator(
                        &mut location_coordinator,
                        core,
                        &tx,
                        &base,
                        live_min_distance_m,
                    );
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let position = coordinator
                            .current_location()
                            .await
                            .ok()
                            .map(|location| (location.latitude, location.longitude));
                        let _ = tx2.send(Event::CurrentLocationReady(position));
                    });
                } else {
                    let _ = tx.send(Event::CurrentLocationReady(None));
                }
            }
            Command::SetScreenSecurity(enabled) => {
                let _ = tx.send(Event::ScreenSecurityChanged(enabled));
            }
            Command::PushReceived => {
                let _ = tx.send(Event::PushReceived);
            }
            Command::PushPayload(raw) => {
                let pushes = crate::notifications::parse(&raw);
                if let [crate::notifications::Push::Activation(app, token)] = pushes.as_slice() {
                    #[cfg(target_family = "wasm")]
                    if let Some((_, core)) = &session {
                        let (core, app, token) = (core.clone(), app.clone(), token.clone());
                        spawn_detached(async move {
                            crate::web_push::acknowledge(&core, &app, &token).await
                        });
                    }
                    continue;
                }
                #[cfg(not(target_family = "wasm"))]
                let raw_others = raw.clone();
                let _ = tx.send(Event::PushPayload(
                    raw,
                    crate::notifications::summary(&pushes),
                ));
                #[cfg(not(target_family = "wasm"))]
                if let (Some((active_id, core)), Some(guard)) = (&session, &session_guard) {
                    let owned = crate::notifications::parse_with_owner(&raw_others);
                    let active_id = active_id.clone();
                    let foreground = owned
                        .iter()
                        .filter(|(owner, _)| {
                            owner.as_deref().is_none_or(|id| id == active_id.as_str())
                        })
                        .map(|(_, push)| push.clone());
                    for push in foreground {
                        notifications.receive(&(active_id.clone(), core.clone()), guard, &tx, push);
                    }
                    let base_others = base.clone();
                    let active_id = active_id.clone();
                    let generation = session_generation.load(std::sync::atomic::Ordering::SeqCst);
                    spawn_detached(async move {
                        let others = crate::push_accounts::restore(
                            &base_others,
                            Some(&active_id),
                            generation,
                        )
                        .await;
                        crate::push_accounts::dispatch_others(&raw_others, &others);
                    });
                }
            }
            Command::PushEndpointReceived(endpoint) => {
                let _ = tx.send(Event::PushEndpointReceived(endpoint));
            }
            Command::RegisterPusher {
                source,
                lang,
                force,
            } => {
                if let (Some(session), Some(guard)) = (&session, &session_guard) {
                    crate::notifications::Registration::start(
                        &mut registration,
                        session,
                        guard,
                        source,
                        lang,
                        force,
                        tx.clone(),
                    );
                }
            }
            Command::NotificationPermissionResult(ok) => {
                let _ = tx.send(Event::NotificationPermissionReady(ok));
            }
            Command::RequestRecordAudioPermission => {
                let ok = crate::platform::request_record_audio_permission();
                let _ = tx.send(Event::RecordAudioPermissionReady(ok));
            }
            Command::ThemeChanged => {
                let _ = tx.send(Event::ThemeChanged);
            }
            Command::SetLiveLocationMinDistance(min_distance_m) => {
                live_min_distance_m = min_distance_m;
                if let Some(coordinator) = &location_coordinator {
                    coordinator.set_min_distance(min_distance_m);
                }
            }
            Command::ResumeSending(guard) => {
                if guard.is_current()
                    && session_guard.as_ref().is_some_and(SessionGuard::is_current)
                    && let Some((_, core)) = &session
                {
                    let core = core.clone();
                    spawn_detached(async move {
                        if guard.is_current() {
                            let _ = core.send_queue_set_enabled(true).await;
                        }
                    });
                }
            }
            Command::SetPresence { state, status_msg } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    spawn_detached(async move {
                        let presence = match state {
                            crate::settings::PresenceMode::Online => sages_core::Presence::Online,
                            crate::settings::PresenceMode::Offline => sages_core::Presence::Offline,
                            crate::settings::PresenceMode::Unavailable => {
                                sages_core::Presence::Unavailable
                            }
                        };
                        let _ = core.set_presence(presence, status_msg).await;
                    });
                }
            }
            Command::SendTypedMessage {
                revision,
                account,
                draft,
                room_id,
                body,
                formatted_body,
                send_type,
                thread_root,
                reply_to,
            } => {
                if let Some((_, core)) = session
                    .as_ref()
                    .filter(|(id, _)| account.as_ref() == Some(id))
                {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let event_room = room_id.clone();
                    let event_root = thread_root.clone();
                    spawn_detached(async move {
                        let in_thread = thread_root.is_some();
                        let result = if let Some(root) = thread_root {
                            core.send_thread_text_typed(
                                room_id,
                                root,
                                body,
                                reply_to,
                                None,
                                formatted_body,
                                send_type,
                            )
                            .await
                        } else if let Some(reply) = reply_to {
                            core.reply_typed(room_id, reply, body, formatted_body, send_type)
                                .await
                        } else {
                            core.send_message_typed(room_id, body, formatted_body, send_type)
                                .await
                        };
                        if in_thread {
                            let _ = tx2.send(Event::ThreadSendResult {
                                revision,
                                account,
                                room_id: event_room,
                                thread_root: event_root,
                                draft,
                                failure: result.err().map(|error| error.to_string()),
                            });
                        } else if let Err(error) = result {
                            let _ = tx2.send(Event::SlashActionMessage(format!("{error}")));
                        }
                    });
                } else {
                    let _ = tx.send(Event::ThreadSendResult {
                        revision,
                        account,
                        room_id,
                        thread_root,
                        draft,
                        failure: Some(crate::l10n::text("no_connection")),
                    });
                }
            }
            Command::SlashAction { room_id, action } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        use crate::components::slash_commands::SlashAction;
                        let result: Result<(), sages_core::FfiError> = match action {
                            SlashAction::Ban { user_id, reason } => {
                                core.ban_user(room_id, user_id, reason).await
                            }
                            SlashAction::Unban { user_id, reason } => {
                                core.unban_user(room_id, user_id, reason).await
                            }
                            SlashAction::Kick { user_id, reason } => {
                                core.kick_user(room_id, user_id, reason).await
                            }
                            SlashAction::Invite { user_id } => {
                                core.invite_user(room_id, user_id).await
                            }
                            SlashAction::Ignore { user_id } => core.ignore_user(user_id).await,
                            SlashAction::Unignore { user_id } => core.unignore_user(user_id).await,
                            SlashAction::SetRoomName(name) => {
                                core.set_room_name(room_id, name).await
                            }
                            SlashAction::SetRoomTopic(topic) => {
                                let rich =
                                    crate::components::markdown::rich_text_from_markdown(&topic);
                                core.set_room_topic(room_id, rich.plain, rich.html).await
                            }
                            SlashAction::SetDisplayName(name) => {
                                core.set_display_name(Some(name)).await
                            }
                            SlashAction::SetRoomDisplayName(name) => {
                                core.set_room_display_name(room_id, name).await
                            }
                            SlashAction::SetRoomAvatarFromMxc(mxc) => {
                                core.set_room_avatar_from_mxc(room_id, mxc).await
                            }
                            SlashAction::SetMyAvatarFromMxc(mxc) => {
                                core.set_avatar_from_mxc(mxc).await
                            }
                            SlashAction::UpgradeRoom(version) => {
                                match core.upgrade_room(room_id, version.clone()).await {
                                    Ok(new_id) => {
                                        let _ = tx2.send(Event::SlashActionMessage(format!(
                                            "Room upgraded to {version}: {new_id}"
                                        )));
                                        Ok(())
                                    }
                                    Err(error) => Err(error),
                                }
                            }
                            SlashAction::LeaveRoom => {
                                let left_room = room_id.clone();
                                match core.leave_room(room_id).await {
                                    Ok(()) => {
                                        let _ =
                                            tx2.send(Event::SlashLeftRoom { room_id: left_room });
                                        Ok(())
                                    }
                                    Err(error) => Err(error),
                                }
                            }
                            _ => Ok(()),
                        };
                        if let Err(error) = result {
                            let _ = tx2.send(Event::SlashActionMessage(format!("{error}")));
                        }
                    });
                }
            }
            Command::LoadMoreRooms => {
                let _ = ROOM_LIST_PAGINATION.request_pages(3);
            }
            Command::PaginateBack { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    spawn_detached(async move {
                        let _ = core.paginate_backwards(room_id, 50).await;
                    });
                }
            }
            Command::SeenBy { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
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
                    spawn_detached(async move {
                        if !core.retry_by_txn(room_id, txn_id).await {
                            let _ = tx2.send(Event::RoomActionFailed(
                                "could not retry the message".to_string(),
                            ));
                        }
                    });
                }
            }
            Command::CancelSend { room_id, txn_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if !core.cancel_by_txn(room_id, txn_id).await {
                            let _ = tx2.send(Event::RoomActionFailed(
                                "could not cancel the message".to_string(),
                            ));
                        }
                    });
                }
            }
            Command::SetTyping { room_id, typing } => {
                typing_timeouts.retain(|_, task| !task.is_finished());
                if let Some(task) = typing_timeouts.remove(&room_id) {
                    task.abort();
                }
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    if typing {
                        let (core, guard, room) = (core.clone(), guard.clone(), room_id.clone());
                        typing_timeouts.insert(
                            room_id.clone(),
                            spawn_detached(async move {
                                matrix_sdk::sleep::sleep(Duration::from_secs(4)).await;
                                if guard.is_current() {
                                    let _ = core.set_typing(room, false).await;
                                }
                            }),
                        );
                    }
                    let (core, guard) = (core.clone(), guard.clone());
                    spawn_detached(async move {
                        if guard.is_current() {
                            let _ = core.set_typing(room_id, typing).await;
                        }
                    });
                }
            }
            Command::ReportContent {
                room_id,
                event_id,
                reason,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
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
                                let _ = tx2.send(Event::RoomActionFailed(
                                    crate::components::core::user_message(
                                        &e.to_string(),
                                        Some("failed_to_submit_report"),
                                    ),
                                ));
                            }
                        }
                    });
                }
            }
            Command::PinEvent {
                room_id,
                event_id,
                pin,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let current = core
                            .get_pinned_events(room_id.clone())
                            .await
                            .unwrap_or_default();
                        let mut next = current.clone();
                        if pin {
                            if !next.contains(&event_id) {
                                next.push(event_id.clone());
                            }
                        } else {
                            next.retain(|id| id != &event_id);
                        }
                        let changed = next != current;
                        if changed {
                            if let Err(e) = core.set_pinned_events(room_id.clone(), next).await {
                                let _ = tx2.send(Event::PinFailed {
                                    message: format!("{e}"),
                                    pinned: pin,
                                });
                                return;
                            }
                            let _ = tx2.send(Event::PinSucceeded { pinned: pin });
                        }
                        let ids = core
                            .get_pinned_events(room_id.clone())
                            .await
                            .unwrap_or_default();
                        let _ = tx2.send(Event::PinnedReady { room_id, ids });
                    });
                }
            }
            Command::LoadPinned { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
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
            Command::FetchEventDetails {
                room_id,
                event_id,
                key,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let event = core.event_details(room_id, event_id).await.ok().flatten();
                        let _ = tx2.send(Event::EventDetailsReady { key, event });
                    });
                }
            }
            Command::FetchLinkPreview { event_id, url } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let preview = core.get_link_preview(url).await.ok().flatten();
                        let _ = tx2.send(Event::LinkPreviewReady { event_id, preview });
                    });
                }
            }
            Command::DownloadAttachment {
                key,
                attachment,
                destination,
            } => {
                if let Some((_, core)) = &session {
                    let first = {
                        let mut active = active_downloads
                            .lock()
                            .unwrap_or_else(|error| error.into_inner());
                        match active.get_mut(&key) {
                            Some(queue) => {
                                queue.push(destination.clone());
                                false
                            }
                            None => {
                                active.insert(key.clone(), Vec::new());
                                true
                            }
                        }
                    };
                    if !first {
                        continue;
                    }
                    let core = core.clone();
                    let base2 = base.clone();
                    let tx2 = tx.clone();
                    let active_downloads = Arc::clone(&active_downloads);
                    spawn_detached(async move {
                        let _ = tx2.send(Event::AttachmentDownloadProgress {
                            key: key.clone(),
                            sent: 0,
                            total: None,
                        });
                        let progress = DownloadProgress {
                            key: key.clone(),
                            tx: tx2.clone(),
                            last_percent: AtomicU8::new(u8::MAX),
                        };
                        let outcome: Result<PathBuf, ()> = async {
                            let bytes = match core
                                .download_attachment_with_progress(
                                    &attachment,
                                    Some(Box::new(progress)),
                                )
                                .await
                            {
                                Ok(bytes) => bytes,
                                Err(error) => {
                                    log::warn!("attachment download failed: {error}");
                                    return Err(());
                                }
                            };
                            #[cfg(not(target_os = "android"))]
                            let save_path = match &destination {
                                AttachmentDownload::Save(path) => Some(path),
                                _ => None,
                            };
                            #[cfg(target_os = "android")]
                            let save_path: Option<&PathBuf> = None;
                            if let Some(path) = save_path {
                                #[cfg(not(target_family = "wasm"))]
                                if let Err(error) = tokio::fs::write(path, &bytes).await {
                                    log::warn!("attachment save failed: {error}");
                                    return Err(());
                                }
                                #[cfg(target_family = "wasm")]
                                if let Err(error) = std::fs::write(path, &bytes) {
                                    log::warn!("attachment save failed: {error}");
                                    return Err(());
                                }
                                return Ok(path.clone());
                            }
                            let dir = base2.join("cache").join("attachments");
                            #[cfg(not(target_family = "wasm"))]
                            if let Err(error) = tokio::fs::create_dir_all(&dir).await {
                                log::warn!("attachment cache directory failed: {error}");
                                return Err(());
                            }
                            #[cfg(target_family = "wasm")]
                            if let Err(error) = std::fs::create_dir_all(&dir) {
                                log::warn!("attachment cache directory failed: {error}");
                                return Err(());
                            }
                            let extension = attachment_extension(&attachment);
                            let path =
                                dir.join(format!("{}.{}", sanitize_filename(&key), extension));
                            if !path.exists() {
                                #[cfg(not(target_family = "wasm"))]
                                if let Err(error) = tokio::fs::write(&path, &bytes).await {
                                    log::warn!("attachment cache write failed: {error}");
                                    return Err(());
                                }
                                #[cfg(target_family = "wasm")]
                                if let Err(error) = std::fs::write(&path, &bytes) {
                                    log::warn!("attachment cache write failed: {error}");
                                    return Err(());
                                }
                            }
                            Ok(path)
                        }
                        .await;
                        match outcome {
                            Ok(path) => {
                                let queued = {
                                    let mut active = active_downloads
                                        .lock()
                                        .unwrap_or_else(|error| error.into_inner());
                                    active.remove(&key).unwrap_or_default()
                                };
                                let path = path.to_string_lossy().into_owned();
                                let _ = tx2.send(Event::AttachmentDownloaded {
                                    key: key.clone(),
                                    path: path.clone(),
                                    destination,
                                });
                                for destination in queued {
                                    let _ = tx2.send(Event::AttachmentDownloaded {
                                        key: key.clone(),
                                        path: path.clone(),
                                        destination,
                                    });
                                }
                            }
                            Err(()) => {
                                let mut active = active_downloads
                                    .lock()
                                    .unwrap_or_else(|error| error.into_inner());
                                active.remove(&key);
                                let _ = tx2.send(Event::AttachmentDownloadFailed { key });
                            }
                        }
                    });
                } else {
                    let _ = tx.send(Event::AttachmentDownloadFailed { key });
                }
            }
            Command::PlayVoice {
                event_id,
                path,
                speed,
            } => {
                if let Some(control) = voice_control.take() {
                    control.stop();
                }
                let tx2 = tx.clone();
                let control = VoiceControl::new(speed);
                voice_control = Some(control.clone());
                #[cfg(not(target_family = "wasm"))]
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
                    let decoder = match rodio::Decoder::try_from(file) {
                        Ok(decoder) => decoder,
                        Err(_) => {
                            let _ = tx2.send(Event::RoomActionFailed(
                                "this audio format cannot be played".to_string(),
                            ));
                            return;
                        }
                    };
                    use rodio::Source as _;
                    let channels = decoder.channels().get().max(1) as usize;
                    let rate = decoder.sample_rate().get().max(1);
                    let source_samples: Vec<f32> = decoder.collect();
                    let mut applied_speed = speed;
                    let mut base_ms: u64 = 0;
                    let mut player = rodio::Player::connect_new(stream.mixer());
                    player.append(stretched_buffer(
                        &source_samples,
                        channels,
                        rate,
                        applied_speed,
                        0,
                    ));
                    let _ = tx2.send(Event::VoiceTick {
                        event_id: event_id.clone(),
                        position_ms: 0,
                    });
                    loop {
                        std::thread::sleep(Duration::from_millis(100));
                        let (stop, current_speed, seek) = control.snapshot();
                        if stop {
                            player.stop();
                            break;
                        }
                        let mut rebuild = false;
                        if let Some(target_ms) = seek {
                            base_ms = target_ms;
                            rebuild = true;
                        }
                        if (current_speed - applied_speed).abs() > f32::EPSILON {
                            if !rebuild {
                                base_ms += (player.get_pos().as_millis() as f64
                                    * applied_speed as f64)
                                    as u64;
                            }
                            applied_speed = current_speed;
                            rebuild = true;
                        }
                        if rebuild {
                            player.stop();
                            player = rodio::Player::connect_new(stream.mixer());
                            player.append(stretched_buffer(
                                &source_samples,
                                channels,
                                rate,
                                applied_speed,
                                base_ms,
                            ));
                        }
                        if player.empty() {
                            break;
                        }
                        let position_ms = base_ms
                            + (player.get_pos().as_millis() as f64 * applied_speed as f64) as u64;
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
                if let Some(control) = voice_control.take() {
                    control.stop();
                }
            }
            Command::SetVoiceSpeed(speed) => {
                if let Some(control) = &voice_control {
                    control.set_speed(speed);
                }
            }
            Command::SeekVoice { position_ms } => {
                if let Some(control) = &voice_control {
                    control.seek(position_ms);
                }
            }
            Command::SendAttachments {
                revision,
                account,
                room_id,
                thread_root,
                items,
                caption,
                formatted_caption,
                reply_to_event_id,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let total = items.len();
                    let result_room = room_id.clone();
                    let result_root = thread_root.clone();
                    spawn_detached(async move {
                        for (index, item) in items.into_iter().enumerate() {
                            let is_last = index + 1 == total;
                            let item_txn = uuid::Uuid::new_v4().to_string();
                            let cap = if is_last { caption.clone() } else { None };
                            let fcap = if is_last {
                                formatted_caption.clone()
                            } else {
                                None
                            };
                            let reply = if is_last {
                                reply_to_event_id.clone()
                            } else {
                                None
                            };
                            if item.as_sticker {
                                let _ = tx2.send(Event::AttachmentUploadProgress {
                                    index,
                                    total,
                                    file_name: item.file_name.clone(),
                                    sent: 0,
                                    total_bytes: Some(item.size_bytes),
                                    room_id: room_id.clone(),
                                    txn_id: String::new(),
                                });
                                let item_file_name = item.file_name.clone();
                                let result = async {
                                    #[cfg(not(target_family = "wasm"))]
                                    let bytes =
                                        tokio::fs::read(&item.path).await.map_err(|error| {
                                            sages_core::FfiError::Msg(error.to_string())
                                        })?;
                                    #[cfg(target_family = "wasm")]
                                    let bytes = item.path.bytes.to_vec();
                                    let image = core.upload_pack_image(bytes, item.mime).await?;
                                    core.send_sticker_mxc(
                                        room_id.clone(),
                                        image.mxc_url,
                                        cap.unwrap_or(item.file_name),
                                        Some(image.info_json),
                                        thread_root.clone(),
                                    )
                                    .await
                                }
                                .await;
                                if let Err(error) = result {
                                    let message = error.to_string();
                                    let message = if message.trim().is_empty() {
                                        crate::l10n::text_with(
                                            "upload_failed_named",
                                            &[&item_file_name],
                                        )
                                    } else {
                                        message
                                    };
                                    let _ = tx2.send(Event::AttachmentUploadFailed { message });
                                    return;
                                }
                                continue;
                            }
                            let progress: Box<dyn sages_core::ProgressObserver> =
                                Box::new(UploadProgress {
                                    tx: tx2.clone(),
                                    index,
                                    total,
                                    file_name: item.file_name.clone(),
                                    room_id: room_id.clone(),
                                    txn_id: item_txn.clone(),
                                });
                            let request = sages_core::SendAttachmentRequest {
                                room_id: room_id.clone(),
                                path: item.path.to_string_lossy().into_owned(),
                                mime: item.mime.clone(),
                                filename: Some(item.file_name.clone()),
                                caption: cap,
                                formatted_caption: fcap,
                                reply_to_event_id: reply,
                                voice_duration_ms: None,
                                voice_waveform: None,
                                is_voice: None,
                                txn_id: Some(item_txn.clone()),
                            };
                            #[cfg(target_family = "wasm")]
                            let result = core
                                .send_attachment_bytes(
                                    request,
                                    item.path.bytes.to_vec(),
                                    Some(progress),
                                    thread_root.clone(),
                                )
                                .await;
                            #[cfg(not(target_family = "wasm"))]
                            let result = core
                                .send_attachment_from_path_with_thread(
                                    request,
                                    Some(progress),
                                    thread_root.clone(),
                                )
                                .await;
                            if let Err(e) = result {
                                let message = format!("{e}");
                                let message = if message.trim().is_empty() {
                                    crate::l10n::text_with(
                                        "upload_failed_named",
                                        &[&item.file_name],
                                    )
                                } else {
                                    message
                                };
                                let _ = tx2.send(Event::AttachmentUploadFailed { message });
                                return;
                            }
                        }
                        if result_root.is_some() {
                            let _ = tx2.send(Event::ThreadSendResult {
                                revision,
                                account,
                                room_id: result_room,
                                thread_root: result_root,
                                draft: None,
                                failure: None,
                            });
                        }
                        let _ = tx2.send(Event::AttachmentUploadFinished);
                    });
                } else {
                    let _ = tx.send(Event::AttachmentUploadFailed {
                        message: "not connected".to_string(),
                    });
                }
            }
            Command::VotePoll {
                room_id,
                event_id,
                answers,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core.send_poll_response(room_id, event_id, answers).await {
                            log::warn!("poll vote failed: {e}");
                            let _ = tx2.send(Event::RoomActionFailed(crate::l10n::text(
                                "failed_to_submit_vote",
                            )));
                        }
                    });
                }
            }
            Command::EndPoll { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.send_poll_end(room_id, event_id).await {
                            Ok(()) => {
                                let _ = tx2.send(Event::PollEnded);
                            }
                            Err(e) => {
                                log::warn!("poll end failed: {e}");
                                let _ = tx2.send(Event::RoomActionFailed(crate::l10n::text(
                                    "failed_to_end_poll",
                                )));
                            }
                        }
                    });
                }
            }
            Command::LoadBookmarks => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.account_data(BOOKMARKS_EVENT_TYPE.to_string()).await {
                            Ok(raw) => {
                                let list = raw
                                    .and_then(|text| {
                                        serde_json::from_str::<BookmarksContent>(&text).ok()
                                    })
                                    .map(|content| content.bookmarks)
                                    .unwrap_or_default();
                                let _ = tx2.send(Event::BookmarksReady(list));
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::BookmarksFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::RemoveBookmark { room_id, event_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.account_data(BOOKMARKS_EVENT_TYPE.to_string()).await {
                            Ok(raw) => {
                                let mut content = raw
                                    .and_then(|text| {
                                        serde_json::from_str::<BookmarksContent>(&text).ok()
                                    })
                                    .unwrap_or_default();
                                content
                                    .bookmarks
                                    .retain(|b| !(b.room_id == room_id && b.event_id == event_id));
                                match serde_json::to_string(&content) {
                                    Ok(encoded) => {
                                        if let Err(e) = core
                                            .set_account_data(
                                                BOOKMARKS_EVENT_TYPE.to_string(),
                                                encoded,
                                            )
                                            .await
                                        {
                                            let _ =
                                                tx2.send(Event::BookmarksFailed(format!("{e}")));
                                            return;
                                        }
                                        let _ = tx2.send(Event::BookmarksReady(content.bookmarks));
                                    }
                                    Err(e) => {
                                        let _ = tx2.send(Event::BookmarksFailed(format!("{e}")));
                                    }
                                }
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::BookmarksFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::ToggleBookmark {
                room_id,
                room_name,
                event_id,
                sender,
                preview,
                timestamp_ms,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let raw = core
                            .account_data(BOOKMARKS_EVENT_TYPE.to_string())
                            .await
                            .unwrap_or(None);
                        let mut content = raw
                            .and_then(|text| serde_json::from_str::<BookmarksContent>(&text).ok())
                            .unwrap_or_default();
                        let existing = content
                            .bookmarks
                            .iter()
                            .position(|b| b.room_id == room_id && b.event_id == event_id);
                        match existing {
                            Some(index) => {
                                content.bookmarks.remove(index);
                            }
                            None => content.bookmarks.push(Bookmark {
                                room_id,
                                room_name,
                                event_id,
                                sender,
                                preview,
                                timestamp_ms,
                                added_at_ms: crate::components::format::local_now()
                                    .timestamp_millis()
                                    .max(0) as u64,
                            }),
                        }
                        match serde_json::to_string(&content) {
                            Ok(encoded) => {
                                if let Err(e) = core
                                    .set_account_data(BOOKMARKS_EVENT_TYPE.to_string(), encoded)
                                    .await
                                {
                                    let _ = tx2.send(Event::BookmarksFailed(format!("{e}")));
                                    return;
                                }
                                let _ = tx2.send(Event::BookmarkToggled {
                                    added: existing.is_none(),
                                });
                                let _ = tx2.send(Event::BookmarksReady(content.bookmarks));
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::BookmarksFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::SearchMessages {
                query,
                room_id,
                generation,
            } => {
                if session.is_none()
                    && let Some(sdk_session) = sdk.session()
                {
                    let backend = sdk_session.backend().clone();
                    let my_user_id = sdk_session.account.user_id.clone();
                    let capabilities = sdk_session.capabilities;
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        protocol_search_page(
                            backend,
                            my_user_id,
                            capabilities,
                            query,
                            room_id,
                            generation,
                            tx2,
                        )
                        .await
                    });
                    continue;
                }
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        search_page(core, query, room_id, generation, 0, tx2).await
                    });
                }
            }
            Command::LoadMoreSearch {
                query,
                room_id,
                offset,
                generation,
            } => {
                if session.is_none()
                    && let Some(sdk_session) = sdk.session()
                {
                    let empty_query = query.clone();
                    let _ = tx.send(Event::SearchResults {
                        query: empty_query,
                        generation,
                        hits: Vec::new(),
                        append: false,
                        next_offset: None,
                    });
                    continue;
                }
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        search_page(core, query, room_id, generation, offset, tx2).await
                    });
                }
            }
            Command::MarkThreadReadAt {
                revision,
                timestamp_ms,
                room_id,
                root_event_id,
                event_id,
                send_public_receipt,
            } => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let core = core.clone();
                    let guard = guard.clone();
                    let tx = tx.clone();
                    spawn_detached(async move {
                        let success = core
                            .mark_thread_read_at(
                                room_id.clone(),
                                root_event_id,
                                event_id.clone(),
                                send_public_receipt,
                            )
                            .await
                            .is_ok();
                        let _ = tx.send(Event::ThreadReadResult {
                            guard,
                            room_id,
                            revision,
                            event_id,
                            timestamp_ms,
                            success,
                        });
                    });
                }
            }
            Command::CloseThread => {
                if let Some(task) = thread_task.take() {
                    task.abort();
                }
            }
            Command::OpenThread {
                revision,
                room_id,
                root_event_id,
            } => {
                if let Some(task) = thread_task.take() {
                    task.abort();
                }
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let (updates, receiver) = crossbeam_channel::unbounded();
                    let (client, room, root) =
                        (core.clone(), room_id.clone(), root_event_id.clone());
                    let spawn_guard = guard.clone();
                    thread_task = Some(spawn_detached(async move {
                        run_thread_timeline(client, room, root, updates, spawn_guard).await;
                    }));
                    let root = root_event_id.clone();
                    let error_room = room_id.clone();
                    start_forwarder(
                        receiver,
                        move |update| match update {
                            TimelineUpdate::Diff(room_id, diff) => Event::ThreadLiveDiff {
                                revision,
                                room_id,
                                root_event_id: root.clone(),
                                diff,
                            },
                            TimelineUpdate::Error(message) => Event::ThreadFailed {
                                revision,
                                room_id: error_room.clone(),
                                root_event_id: root.clone(),
                                message,
                            },
                        },
                        tx.clone(),
                        guard.clone(),
                    );
                } else {
                    let _ = tx.send(Event::ThreadFailed {
                        revision,
                        room_id,
                        root_event_id,
                        message: crate::l10n::text("no_connection"),
                    });
                }
            }
            Command::SetReactionNotifications { enabled } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.set_reaction_notifications_enabled(enabled).await {
                            Ok(()) => {
                                let _ = tx2.send(Event::ReactionNotificationsReady(enabled));
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::PushRuleToggleFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::SetPushRuleEnabled {
                kind,
                rule_id,
                enabled,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let rule_out = rule_id.clone();
                    spawn_detached(async move {
                        match core.set_push_rule_enabled(kind, rule_id, enabled).await {
                            Ok(()) => {
                                let _ = tx2.send(Event::PushRuleToggled {
                                    rule_id: rule_out,
                                    enabled,
                                });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::PushRuleToggleFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::SetDefaultNotificationMode {
                is_encrypted,
                is_one_to_one,
                mode,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core
                            .set_default_room_notification_mode(
                                is_encrypted,
                                is_one_to_one,
                                mode.clone(),
                            )
                            .await
                        {
                            Ok(()) => {
                                let _ = tx2.send(Event::NotificationModeChanged {
                                    is_encrypted,
                                    is_one_to_one,
                                    mode,
                                });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::PushRuleToggleFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::AddNotificationKeyword { keyword } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core.add_notification_keyword(keyword).await {
                            let _ = tx2.send(Event::NotificationKeywordAddFailed(format!("{e}")));
                            return;
                        }
                        let keywords = core.get_notification_keywords().await.unwrap_or_default();
                        let _ = tx2.send(Event::KeywordChanged { keywords });
                    });
                }
            }
            Command::RemoveNotificationKeyword { keyword } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core.remove_notification_keyword(keyword).await {
                            let _ = tx2.send(Event::PushRuleToggleFailed(format!("{e}")));
                            return;
                        }
                        let keywords = core.get_notification_keywords().await.unwrap_or_default();
                        let _ = tx2.send(Event::KeywordChanged { keywords });
                    });
                }
            }
            Command::LoadRoomInfo { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.room_info_snapshot(room_id).await {
                            Ok(Some(snapshot)) => {
                                let _ = tx2.send(Event::RoomInfoReady(snapshot));
                            }
                            Ok(None) => {
                                let _ =
                                    tx2.send(Event::RoomInfoFailed("room not found".to_string()));
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::RoomInfoFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::LoadRoomProfile { room_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Ok(Some(profile)) = core.room_profile(room_id.clone()).await {
                            let _ = tx2.send(Event::RoomProfileReady {
                                room_id: room_id.clone(),
                                profile,
                            });
                        }
                        if let Ok(levels) = core.room_power_levels(room_id.clone()).await {
                            let _ = tx2.send(Event::RoomPowerLevelsReady { room_id, levels });
                        }
                    });
                }
            }
            Command::LoadNotificationSettings => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let mut rules: Vec<(String, bool)> = Vec::new();
                        for toggle in NOTIFICATION_TOGGLES {
                            let mut enabled = toggle.default_ui_value;
                            for binding in toggle.rules {
                                if let Ok(value) = core
                                    .is_push_rule_enabled(
                                        binding.kind.clone(),
                                        binding.rule_id.to_string(),
                                    )
                                    .await
                                {
                                    enabled = if toggle.inverted_semantics {
                                        !value
                                    } else {
                                        value
                                    };
                                }
                            }
                            rules.push((toggle.id.to_string(), enabled));
                        }
                        let mut defaults = [
                            sages_core::FfiRoomNotificationMode::AllMessages,
                            sages_core::FfiRoomNotificationMode::AllMessages,
                            sages_core::FfiRoomNotificationMode::AllMessages,
                            sages_core::FfiRoomNotificationMode::AllMessages,
                        ];
                        for (slot, is_encrypted) in [(0usize, false), (1, true)] {
                            if let Ok(mode) = core
                                .get_default_room_notification_mode(is_encrypted, true)
                                .await
                            {
                                defaults[slot] = mode;
                            }
                            if let Ok(mode) = core
                                .get_default_room_notification_mode(is_encrypted, false)
                                .await
                            {
                                defaults[slot + 2] = mode;
                            }
                        }
                        let keywords = core.get_notification_keywords().await.unwrap_or_default();
                        let reactions = core
                            .is_reaction_notifications_enabled()
                            .await
                            .unwrap_or(false);
                        let _ = tx2.send(Event::ReactionNotificationsReady(reactions));
                        let _ = tx2.send(Event::NotificationRulesReady {
                            rules,
                            defaults,
                            keywords,
                        });
                    });
                } else {
                    let _ = tx.send(Event::NotificationRulesFailed("not connected".to_string()));
                }
            }
            Command::UploadWallpaperImage {
                path,
                mime,
                room_id,
            } => {
                if let Some((_, core)) = &session {
                    let _ = tx.send(Event::WallpaperUploadStarted);
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        const MAX: u64 = 8 * 1024 * 1024;
                        #[cfg(target_family = "wasm")]
                        let size = path.bytes.len() as u64;
                        #[cfg(not(target_family = "wasm"))]
                        let size = match std::fs::metadata(&path) {
                            Ok(meta) => meta.len(),
                            Err(_) => {
                                let _ = tx2.send(Event::WallpaperFailed(
                                    "wallpaper_upload_failed".to_string(),
                                ));
                                return;
                            }
                        };
                        if size > MAX {
                            let _ = tx2.send(Event::WallpaperFailed(
                                "wallpaper_image_too_large".to_string(),
                            ));
                            return;
                        }
                        if !mime.starts_with("image/") {
                            let _ = tx2.send(Event::WallpaperFailed(
                                "wallpaper_pick_image_only".to_string(),
                            ));
                            return;
                        }
                        let bytes = match crate::platform::read_picked(&path) {
                            Ok(bytes) => bytes,
                            Err(_) => {
                                let _ = tx2.send(Event::WallpaperFailed(
                                    "wallpaper_upload_failed".to_string(),
                                ));
                                return;
                            }
                        };
                        let mxc = match core.upload_bytes(bytes, mime).await {
                            Ok(mxc) => mxc,
                            Err(e) => {
                                let _ = tx2.send(Event::WallpaperFailed(format!("{e}")));
                                return;
                            }
                        };
                        let _ = tx2.send(Event::WallpaperUploaded { mxc, room_id });
                    });
                }
            }
            Command::LoadWallpaper { .. } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let global = core
                            .account_data(WALLPAPER_EVENT_TYPE.to_string())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| serde_json::from_str::<WallpaperConfig>(&raw).ok())
                            .map(|config| config.clamped())
                            .filter(|config| {
                                config
                                    .url
                                    .as_deref()
                                    .is_some_and(|url| !url.trim().is_empty())
                            });
                        let rooms = core
                            .account_data(WALLPAPER_ROOMS_EVENT_TYPE.to_string())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| {
                                serde_json::from_str::<
                                    std::collections::HashMap<String, WallpaperConfig>,
                                >(&raw)
                                .ok()
                            })
                            .map(|map| {
                                map.into_iter()
                                    .map(|(room, config)| (room, config.clamped()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let _ = tx2.send(Event::WallpaperReady { global, rooms });
                    });
                }
            }
            Command::SetWallpaperImage { .. }
            | Command::SetWallpaperOpacity { .. }
            | Command::SetWallpaperBlur { .. }
            | Command::RemoveWallpaper { .. }
            | Command::DisableWallpaperForRoom { .. } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let command = cmd;
                    spawn_detached(async move {
                        let _write_guard = WALLPAPER_WRITE_LOCK.lock().await;
                        let global = core
                            .account_data(WALLPAPER_EVENT_TYPE.to_string())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| serde_json::from_str::<WallpaperConfig>(&raw).ok())
                            .map(|config| config.clamped());
                        let mut rooms = core
                            .account_data(WALLPAPER_ROOMS_EVENT_TYPE.to_string())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| {
                                serde_json::from_str::<
                                    std::collections::HashMap<String, WallpaperConfig>,
                                >(&raw)
                                .ok()
                            })
                            .unwrap_or_default();
                        let base = global.clone().unwrap_or_default();
                        match command {
                            Command::SetWallpaperImage { mxc_url, room_id } => {
                                if !mxc_url.starts_with("mxc://") {
                                    let _ = tx2
                                        .send(Event::WallpaperFailed("not an mxc uri".to_string()));
                                    return;
                                }
                                match room_id {
                                    None => {
                                        let next = WallpaperConfig {
                                            url: Some(mxc_url),
                                            ..base.clamped()
                                        }
                                        .clamped();
                                        if write_wallpaper(&core, WALLPAPER_EVENT_TYPE, &next)
                                            .await
                                            .is_err()
                                        {
                                            let _ = tx2.send(Event::WallpaperFailed(
                                                "could not save wallpaper".to_string(),
                                            ));
                                            return;
                                        }
                                    }
                                    Some(room) => {
                                        let current =
                                            rooms.get(&room).cloned().unwrap_or(base.clone());
                                        rooms.insert(
                                            room,
                                            WallpaperConfig {
                                                url: Some(mxc_url),
                                                ..current.clamped()
                                            }
                                            .clamped(),
                                        );
                                        if write_wallpaper_rooms(&core, &rooms).await.is_err() {
                                            let _ = tx2.send(Event::WallpaperFailed(
                                                "could not save room wallpaper".to_string(),
                                            ));
                                            return;
                                        }
                                    }
                                }
                            }
                            Command::SetWallpaperOpacity { opacity, room_id } => {
                                let value =
                                    opacity.clamp(WALLPAPER_MIN_OPACITY, WALLPAPER_MAX_OPACITY);
                                match room_id {
                                    None => {
                                        if let Some(current) = global.clone() {
                                            let next = WallpaperConfig {
                                                opacity: value,
                                                ..current
                                            }
                                            .clamped();
                                            if write_wallpaper(&core, WALLPAPER_EVENT_TYPE, &next)
                                                .await
                                                .is_err()
                                            {
                                                let _ = tx2.send(Event::WallpaperFailed(
                                                    "could not save wallpaper".to_string(),
                                                ));
                                                return;
                                            }
                                        }
                                    }
                                    Some(room) => {
                                        let current =
                                            rooms.get(&room).cloned().unwrap_or(base.clone());
                                        rooms.insert(
                                            room,
                                            WallpaperConfig {
                                                opacity: value,
                                                ..current.clamped()
                                            }
                                            .clamped(),
                                        );
                                        if write_wallpaper_rooms(&core, &rooms).await.is_err() {
                                            let _ = tx2.send(Event::WallpaperFailed(
                                                "could not save room wallpaper".to_string(),
                                            ));
                                            return;
                                        }
                                    }
                                }
                            }
                            Command::SetWallpaperBlur { blur, room_id } => {
                                let value = blur.clamp(WALLPAPER_MIN_BLUR, WALLPAPER_MAX_BLUR);
                                match room_id {
                                    None => {
                                        if let Some(current) = global.clone() {
                                            let next = WallpaperConfig {
                                                blur: value,
                                                ..current
                                            }
                                            .clamped();
                                            if write_wallpaper(&core, WALLPAPER_EVENT_TYPE, &next)
                                                .await
                                                .is_err()
                                            {
                                                let _ = tx2.send(Event::WallpaperFailed(
                                                    "could not save wallpaper".to_string(),
                                                ));
                                                return;
                                            }
                                        }
                                    }
                                    Some(room) => {
                                        let current =
                                            rooms.get(&room).cloned().unwrap_or(base.clone());
                                        rooms.insert(
                                            room,
                                            WallpaperConfig {
                                                blur: value,
                                                ..current.clamped()
                                            }
                                            .clamped(),
                                        );
                                        if write_wallpaper_rooms(&core, &rooms).await.is_err() {
                                            let _ = tx2.send(Event::WallpaperFailed(
                                                "could not save room wallpaper".to_string(),
                                            ));
                                            return;
                                        }
                                    }
                                }
                            }
                            Command::RemoveWallpaper { room_id } => match room_id {
                                None => {
                                    if global.is_none() {
                                        return;
                                    }
                                    let blank = WallpaperConfig::default().clamped();
                                    if write_wallpaper(&core, WALLPAPER_EVENT_TYPE, &blank)
                                        .await
                                        .is_err()
                                    {
                                        let _ = tx2.send(Event::WallpaperFailed(
                                            "could not save wallpaper".to_string(),
                                        ));
                                        return;
                                    }
                                }
                                Some(room) => {
                                    if rooms.remove(&room).is_none() {
                                        return;
                                    }
                                    if write_wallpaper_rooms(&core, &rooms).await.is_err() {
                                        let _ = tx2.send(Event::WallpaperFailed(
                                            "could not save room wallpaper".to_string(),
                                        ));
                                        return;
                                    }
                                }
                            },
                            Command::DisableWallpaperForRoom { room_id } => {
                                rooms.insert(room_id, WallpaperConfig::default().clamped());
                                if write_wallpaper_rooms(&core, &rooms).await.is_err() {
                                    let _ = tx2.send(Event::WallpaperFailed(
                                        "could not save room wallpaper".to_string(),
                                    ));
                                    return;
                                }
                            }
                            _ => return,
                        }
                        let global = core
                            .account_data(WALLPAPER_EVENT_TYPE.to_string())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| serde_json::from_str::<WallpaperConfig>(&raw).ok())
                            .map(|config| config.clamped())
                            .filter(|config| {
                                config
                                    .url
                                    .as_deref()
                                    .is_some_and(|url| !url.trim().is_empty())
                            });
                        let rooms = core
                            .account_data(WALLPAPER_ROOMS_EVENT_TYPE.to_string())
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| {
                                serde_json::from_str::<
                                    std::collections::HashMap<String, WallpaperConfig>,
                                >(&raw)
                                .ok()
                            })
                            .map(|map| {
                                map.into_iter()
                                    .map(|(room, config)| (room, config.clamped()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let _ = tx2.send(Event::WallpaperReady { global, rooms });
                    });
                }
            }
            Command::LoadSpaces => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let spaces = core.my_spaces().await;
                        let _ = tx2.send(Event::SpacesReady(spaces));
                        let unread = core.space_unread_counts().await;
                        let _ = tx2.send(Event::SpaceUnreadReady(
                            unread
                                .into_iter()
                                .map(|entry| (entry.space_id.clone(), entry))
                                .collect(),
                        ));
                    });
                }
            }
            Command::CreateSpace {
                name,
                topic,
                is_public,
                invitees,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core
                            .create_space(name.clone(), topic, is_public, invitees)
                            .await
                        {
                            Ok(room_id) => {
                                let _ = tx2.send(Event::SpaceCreated { room_id, name });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::SpacesFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::LoadSpaceHierarchy {
                space_id,
                from,
                generation,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let append = from.is_some();
                    spawn_detached(async move {
                        match core
                            .space_hierarchy(space_id.clone(), from, 50, None, false)
                            .await
                        {
                            Ok(page) => {
                                let _ = tx2.send(Event::SpaceHierarchyReady {
                                    space_id,
                                    page,
                                    append,
                                    generation,
                                });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::SpaceHierarchyFailed {
                                    space_id,
                                    generation,
                                    message: e.to_string(),
                                });
                            }
                        }
                    });
                }
            }
            Command::LoadMediaCache { room_id } => {
                if let Some((account_id, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let store_dir = base_store_dir().join("accounts").join(account_id);
                    spawn_detached(async move {
                        let items = core.collect_media_items_public(room_id).await;
                        let _ = tx2.send(Event::MediaCacheReady(items));
                        let overview = core.media_cache_overview_public(&store_dir).await;
                        let _ = tx2.send(Event::MediaCacheOverviewReady(overview));
                    });
                }
            }
            Command::LoadThreadUnread { room_id } => {
                if let (Some((_, core)), Some(guard)) = (&session, &session_guard) {
                    let guard = guard.clone();
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let counts = core.thread_unread_counts(room_id.clone()).await;
                        let map: std::collections::HashMap<_, _> = counts
                            .into_iter()
                            .map(|c| (c.thread_id.clone(), c))
                            .collect();
                        let _ = tx2.send(Event::ThreadUnread {
                            room_id,
                            guard,
                            counts: map,
                        });
                    });
                }
            }
            Command::ClearMediaCache { room_id } => {
                if let Some((account_id, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let store_dir = base_store_dir().join("accounts").join(account_id);
                    spawn_detached(async move {
                        let items = core.collect_media_items_public(room_id.clone()).await;
                        let uris: Vec<String> = items
                            .into_iter()
                            .flat_map(|item| {
                                let mut uris = vec![item.uri];
                                if let Some(thumb) = item.thumbnail_uri {
                                    uris.push(thumb);
                                }
                                uris
                            })
                            .collect();
                        if let Err(e) = core.clear_media_uris_public(uris).await {
                            let _ = tx2.send(Event::MediaCacheFailed(format!("{e}")));
                            return;
                        }
                        let items = core.collect_media_items_public(room_id).await;
                        let _ = tx2.send(Event::MediaCacheReady(items));
                        let overview = core.media_cache_overview_public(&store_dir).await;
                        let _ = tx2.send(Event::MediaCacheOverviewReady(overview));
                    });
                }
            }
            Command::ClearMediaType { kind } => {
                if let Some((account_id, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let store_dir = base_store_dir().join("accounts").join(account_id);
                    spawn_detached(async move {
                        if let Err(e) = core.clear_media_type_public(&kind).await {
                            let _ = tx2.send(Event::MediaCacheFailed(format!("{e}")));
                            return;
                        }
                        let items = core.collect_media_items_public(None).await;
                        let _ = tx2.send(Event::MediaCacheReady(items));
                        let overview = core.media_cache_overview_public(&store_dir).await;
                        let _ = tx2.send(Event::MediaCacheOverviewReady(overview));
                    });
                }
            }
            Command::ClearMediaUris { uris } => {
                if let Some((account_id, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    let store_dir = base_store_dir().join("accounts").join(account_id);
                    spawn_detached(async move {
                        if let Err(e) = core.clear_media_uris_public(uris).await {
                            let _ = tx2.send(Event::MediaCacheFailed(format!("{e}")));
                            return;
                        }
                        let items = core.collect_media_items_public(None).await;
                        let _ = tx2.send(Event::MediaCacheReady(items));
                        let overview = core.media_cache_overview_public(&store_dir).await;
                        let _ = tx2.send(Event::MediaCacheOverviewReady(overview));
                    });
                }
            }
            Command::LoadMediaGallery { room_id, limit } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let events = core.recent_media_events(room_id.clone(), limit).await;
                        let _ = tx2.send(Event::MediaGalleryReady {
                            room_id,
                            events,
                            limit,
                        });
                    });
                }
            }
            Command::SendSticker {
                room_id,
                mxc_url,
                body,
                info_json,
                thread_root_event_id,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core
                            .send_sticker_mxc(
                                room_id,
                                mxc_url,
                                body,
                                info_json,
                                thread_root_event_id,
                            )
                            .await
                        {
                            let _ = tx.send(Event::RoomActionFailed(crate::l10n::text(
                                "failed_to_send_sticker",
                            )));
                        }
                    });
                }
            }
            Command::ForwardEvents {
                source_room_id,
                event_ids,
                target_room_ids,
                comment,
                attachments,
            } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        let comment = comment.filter(|text| !text.trim().is_empty());
                        let total_messages = event_ids.len() + attachments.len();
                        let total_rooms = target_room_ids.len();
                        let mut results = Vec::new();
                        for (room_index, target) in target_room_ids.iter().enumerate() {
                            let _ = tx2.send(Event::ForwardBatchProgress {
                                completed_rooms: room_index,
                                total_rooms,
                                current_message: 0,
                                total_messages,
                            });
                            let mut successful = 0usize;
                            let mut first_error: Option<String> = None;
                            let room_status =
                                |stage: ForwardStage,
                                 current: usize,
                                 successful: usize,
                                 first_error: &Option<String>| {
                                    ForwardRoomStatus {
                                        room_id: target.clone(),
                                        stage,
                                        current_message: current,
                                        total_messages,
                                        successful_messages: successful,
                                        error_message: first_error.clone(),
                                    }
                                };
                            let _ = tx2.send(Event::ForwardRoomStatus(room_status(
                                ForwardStage::Sending,
                                0,
                                0,
                                &first_error,
                            )));
                            if let Some(comment) = &comment {
                                let (body, formatted) =
                                    match crate::components::markdown::parse_composer_markdown(
                                        comment,
                                    ) {
                                        Some(parsed) => {
                                            (parsed.plain_body, Some(parsed.formatted_body))
                                        }
                                        None => (comment.clone(), None),
                                    };
                                if core
                                    .send_message(target.clone(), body, formatted)
                                    .await
                                    .is_err()
                                    && first_error.is_none()
                                {
                                    first_error = Some(crate::l10n::text(
                                        "some_messages_could_not_be_forwarded",
                                    ));
                                }
                            }
                            for (index, event_id) in event_ids.iter().enumerate() {
                                let _ = tx2.send(Event::ForwardBatchProgress {
                                    completed_rooms: room_index,
                                    total_rooms,
                                    current_message: index + 1,
                                    total_messages,
                                });
                                match core
                                    .forward_event(
                                        source_room_id.clone(),
                                        event_id.clone(),
                                        vec![target.clone()],
                                    )
                                    .await
                                {
                                    Ok(result) if result.sent.iter().any(|id| id == target) => {
                                        successful += 1;
                                    }
                                    Ok(_) => {
                                        if first_error.is_none() {
                                            first_error = Some(crate::l10n::text(
                                                "some_messages_could_not_be_forwarded",
                                            ));
                                        }
                                        let _ =
                                            tx2.send(Event::RoomActionFailed(crate::l10n::text(
                                                "could_not_forward_the_message_try_again",
                                            )));
                                    }
                                    Err(e) => {
                                        if first_error.is_none() {
                                            first_error = Some(crate::l10n::text(
                                                "some_messages_could_not_be_forwarded",
                                            ));
                                        }
                                        let _ = tx2.send(Event::RoomActionFailed(
                                            crate::components::core::user_message(
                                                &e.to_string(),
                                                Some("could_not_forward_the_message_try_again"),
                                            ),
                                        ));
                                    }
                                }
                            }
                            let _ = tx2.send(Event::ForwardRoomStatus(room_status(
                                ForwardStage::Sending,
                                event_ids.len(),
                                successful,
                                &first_error,
                            )));
                            for attachment in &attachments {
                                let request = sages_core::SendAttachmentRequest {
                                    room_id: target.clone(),
                                    path: attachment.path.to_string_lossy().into_owned(),
                                    mime: attachment.mime.clone(),
                                    filename: Some(attachment.file_name.clone()),
                                    caption: None,
                                    formatted_caption: None,
                                    reply_to_event_id: None,
                                    voice_duration_ms: None,
                                    voice_waveform: None,
                                    is_voice: None,
                                    txn_id: None,
                                };
                                #[cfg(target_family = "wasm")]
                                let result = core
                                    .send_attachment_bytes(
                                        request,
                                        attachment.path.bytes.to_vec(),
                                        None,
                                        None,
                                    )
                                    .await;
                                #[cfg(not(target_family = "wasm"))]
                                let result = core.send_attachment_from_path(request, None).await;
                                match result {
                                    Ok(()) => successful += 1,
                                    Err(_) => {
                                        if first_error.is_none() {
                                            first_error = Some(crate::l10n::text(
                                                "some_messages_could_not_be_forwarded",
                                            ));
                                        }
                                    }
                                }
                            }
                            let final_stage = if total_messages > 0 && successful == total_messages
                            {
                                ForwardStage::Success
                            } else if successful > 0 && successful < total_messages {
                                ForwardStage::PartialSuccess
                            } else {
                                ForwardStage::Failed
                            };
                            let _ = tx2.send(Event::ForwardRoomStatus(room_status(
                                final_stage,
                                total_messages,
                                successful,
                                &first_error,
                            )));
                            results.push(ForwardRoomResult {
                                room_id: target.clone(),
                                successful,
                                attempted: total_messages,
                            });
                        }
                        let _ = tx2.send(Event::ForwardComplete { results });
                    });
                }
            }
            Command::JoinRoomById { room_id_or_alias } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core
                            .join_by_id_or_alias(room_id_or_alias.clone(), Vec::new())
                            .await
                        {
                            Ok(()) => {
                                let _ = tx2.send(Event::JoinRoomResult {
                                    room_id: room_id_or_alias,
                                    ok: true,
                                    message: None,
                                });
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::JoinRoomResult {
                                    room_id: room_id_or_alias,
                                    ok: false,
                                    message: Some(format!("{e}")),
                                });
                            }
                        }
                    });
                }
            }
            Command::LoadPublicRooms { search } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        match core.public_rooms(None, Some(search), 50, None, None).await {
                            Ok(page) => {
                                let _ = tx2.send(Event::PublicRoomsReady(page.rooms));
                            }
                            Err(e) => {
                                let _ = tx2.send(Event::PublicRoomsFailed(format!("{e}")));
                            }
                        }
                    });
                }
            }
            Command::IgnoreUser { user_id } => {
                if let Some((_, core)) = &session {
                    let core = core.clone();
                    let tx2 = tx.clone();
                    spawn_detached(async move {
                        if let Err(e) = core.ignore_user(user_id).await {
                            let _ = tx2.send(Event::RoomActionFailed(format!("{e}")));
                        }
                    });
                }
            }
            Command::SessionReady { id, core, guard } => {
                if !guard.is_current() {
                    continue;
                }
                session_guard = Some(guard);
                session = Some((id, core.clone()));
                let _ = ensure_location_coordinator(
                    &mut location_coordinator,
                    &core,
                    &tx,
                    &base,
                    live_min_distance_m,
                );
            }
            Command::SwitchAccount {
                account_id,
                persist_default,
                route,
            } => {
                let target = accounts::load_accounts(&base)
                    .accounts
                    .into_iter()
                    .find(|a| a.id == account_id);
                if !target.as_ref().is_some_and(|a| a.token_valid) {
                    let _ = tx.send(Event::SessionExpired { account_id });
                    continue;
                }
                if let Some(protocol) = target.as_ref().map(|a| a.protocol.clone())
                    && protocol != ProtocolKind::Matrix
                {
                    let already_active = sdk
                        .session()
                        .is_some_and(|active| active.account.id == account_id);
                    if !already_active {
                        let account = target.as_ref().expect("checked above");
                        sdk.register_account(SdkAccount {
                            id: account.id.clone(),
                            protocol: protocol.clone(),
                            user_id: account.user_id.clone(),
                            store_dir: accounts::account_store_dir(&base, &account.id),
                        });
                        if let Err(error) = sdk.switch_to(&account.id).await {
                            let _ = tx.send(Event::RoomActionFailed(error.to_string()));
                            continue;
                        }
                    }
                    stop_matrix_session(&mut session, &mut session_guard, &session_generation)
                        .await;
                    sdk_generation.fetch_add(1, Ordering::SeqCst);
                    if let Some(account) = target {
                        let _ = tx.send(Event::AccountFocused {
                            account_id: account.id.clone(),
                            user_id: account.user_id,
                            protocol,
                            capabilities: Some(sdk.capabilities()),
                            route,
                            persist_default,
                        });
                    }
                    let _ = cmd_tx_holder.send(Command::SdkChats);
                    continue;
                }
                if session.as_ref().is_some_and(|(id, _)| id == &account_id) {
                    if let Some(account) = target {
                        let _ = tx.send(Event::AccountFocused {
                            account_id: account.id,
                            user_id: account.user_id,
                            protocol: account.protocol,
                            capabilities: None,
                            route,
                            persist_default,
                        });
                    }
                    continue;
                }
                if !sages_core::has_session_file(&accounts::account_store_dir(&base, &account_id)) {
                    let _ = tx.send(Event::SessionExpired { account_id });
                    continue;
                }
                if sdk.session().is_some() {
                    sdk_generation.fetch_add(1, Ordering::SeqCst);
                    sdk.disconnect_active();
                }
                let previous = session.as_ref().map(|(id, _)| id.clone());
                stop_matrix_session(&mut session, &mut session_guard, &session_generation).await;
                let restored = restore_active(
                    &base,
                    &tx,
                    &session_generation,
                    true,
                    &unread_total,
                    &notifications,
                    Some(&account_id),
                    persist_default,
                )
                .await;
                let restored = match restored {
                    Some(restored) => Some(restored),
                    None => {
                        let _ = tx.send(Event::SessionExpired {
                            account_id: account_id.clone(),
                        });
                        if let Some(previous) = previous {
                            let recovered = restore_active(
                                &base,
                                &tx,
                                &session_generation,
                                false,
                                &unread_total,
                                &notifications,
                                Some(&previous),
                                false,
                            )
                            .await;
                            if recovered.is_some() {
                                let _ = tx.send(Event::AccountFocused {
                                    account_id: previous.clone(),
                                    user_id: accounts::load_accounts(&base)
                                        .accounts
                                        .iter()
                                        .find(|a| a.id == previous)
                                        .map(|a| a.user_id.clone())
                                        .unwrap_or_default(),
                                    protocol: ProtocolKind::Matrix,
                                    capabilities: None,
                                    route: None,
                                    persist_default: false,
                                });
                            }
                            recovered
                        } else {
                            None
                        }
                    }
                };
                session_guard = restored.as_ref().map(|(_, _, g)| g.clone());
                session = restored.map(|(id, core, _)| (id, core));
                if let Some(account) = target
                    && session.as_ref().is_some_and(|(id, _)| id == &account.id)
                {
                    let _ = tx.send(Event::AccountFocused {
                        account_id: account.id,
                        user_id: account.user_id,
                        protocol: account.protocol,
                        capabilities: None,
                        route,
                        persist_default,
                    });
                }
            }
            Command::SdkLogin {
                protocol,
                user,
                secret,
            } => {
                let account_id = accounts::new_account_id();
                let store_dir = accounts::account_store_dir(&base, &account_id);
                let credentials = if protocol == ProtocolKind::Chatmail && secret.starts_with("DC")
                {
                    Credentials::Qr { payload: secret }
                } else {
                    Credentials::Password {
                        user: user.clone(),
                        password: secret,
                    }
                };
                let sdk_account = SdkAccount {
                    id: account_id.clone(),
                    protocol: protocol.clone(),
                    user_id: user.clone(),
                    store_dir: store_dir.clone(),
                };
                let login = tokio::time::timeout(
                    Duration::from_secs(15),
                    sdk.login(sdk_account, credentials),
                )
                .await;
                match login {
                    Ok(Ok(active)) => {
                        let active_capabilities = active.capabilities;
                        let replaced = accounts::load_accounts(&base)
                            .accounts
                            .into_iter()
                            .find(|a| a.user_id == user && a.id != account_id)
                            .map(|a| a.id);
                        if let Some(id) = replaced {
                            sdk.remove_account(&id).await;
                            let _ = remove_account_data(&base, &id);
                        }
                        stop_matrix_session(&mut session, &mut session_guard, &session_generation)
                            .await;
                        let mut file = accounts::load_accounts(&base);
                        file.accounts.retain(|a| a.user_id != user);
                        file.accounts.push(StoredAccount {
                            id: account_id.clone(),
                            user_id: user.clone(),
                            homeserver: String::new(),
                            protocol: protocol.clone(),
                            added_at_ms: web_time::SystemTime::now()
                                .duration_since(web_time::UNIX_EPOCH)
                                .map(|d| d.as_millis())
                                .ok()
                                .and_then(|ms| u64::try_from(ms).ok())
                                .unwrap_or(0),
                            share_history_on_invite: true,
                            room_privacy: std::collections::HashMap::new(),
                            token_valid: true,
                        });
                        file.active_id = Some(account_id.clone());
                        accounts::save_accounts(&base, &file);
                        sdk_generation.fetch_add(1, Ordering::SeqCst);
                        let _ = tx.send(Event::AccountFocused {
                            account_id: account_id.clone(),
                            user_id: user.clone(),
                            protocol: protocol.clone(),
                            capabilities: Some(active_capabilities),
                            route: None,
                            persist_default: true,
                        });
                        let _ = cmd_tx_holder.send(Command::SdkChats);
                        let _ = tx.send(Event::AccountsChanged);
                    }
                    Ok(Err(error)) => {
                        let _ = remove_account_data(&base, &account_id);
                        let _ = tx.send(Event::SdkLoginFailed(error.to_string()));
                    }
                    Err(_) => {
                        let _ = remove_account_data(&base, &account_id);
                        let _ = tx.send(Event::SdkLoginFailed("connection timed out".to_owned()));
                    }
                }
            }
            #[cfg(not(target_family = "wasm"))]
            Command::IrcLogin {
                account_id,
                options,
            } => {
                let editing = account_id.is_some();
                let account_id = account_id.unwrap_or_else(accounts::new_account_id);
                let store_dir = accounts::account_store_dir(&base, &account_id);
                let user = options.user_id();
                let sdk_account = SdkAccount {
                    id: account_id.clone(),
                    protocol: ProtocolKind::Irc,
                    user_id: user.clone(),
                    store_dir,
                };
                let login = tokio::time::timeout(
                    Duration::from_secs(25),
                    sdk.login_irc(sdk_account, options),
                )
                .await;
                match login {
                    Ok(Ok(active)) => {
                        let active_capabilities = active.capabilities;
                        stop_matrix_session(&mut session, &mut session_guard, &session_generation)
                            .await;
                        let mut file = accounts::load_accounts(&base);
                        if let Some(existing) =
                            file.accounts.iter_mut().find(|a| a.id == account_id)
                        {
                            existing.user_id = user.clone();
                            existing.protocol = ProtocolKind::Irc;
                            existing.token_valid = true;
                        } else {
                            file.accounts.push(StoredAccount {
                                id: account_id.clone(),
                                user_id: user.clone(),
                                homeserver: String::new(),
                                protocol: ProtocolKind::Irc,
                                added_at_ms: web_time::SystemTime::now()
                                    .duration_since(web_time::UNIX_EPOCH)
                                    .map(|d| d.as_millis())
                                    .ok()
                                    .and_then(|ms| u64::try_from(ms).ok())
                                    .unwrap_or(0),
                                share_history_on_invite: true,
                                room_privacy: std::collections::HashMap::new(),
                                token_valid: true,
                            });
                        }
                        file.active_id = Some(account_id.clone());
                        accounts::save_accounts(&base, &file);
                        sdk_generation.fetch_add(1, Ordering::SeqCst);
                        let _ = tx.send(Event::AccountFocused {
                            account_id: account_id.clone(),
                            user_id: user.clone(),
                            protocol: ProtocolKind::Irc,
                            capabilities: Some(active_capabilities),
                            route: None,
                            persist_default: true,
                        });
                        let _ = cmd_tx_holder.send(Command::SdkChats);
                        let _ = tx.send(Event::AccountsChanged);
                    }
                    Ok(Err(error)) => {
                        if !editing {
                            let _ = remove_account_data(&base, &account_id);
                        }
                        let _ = tx.send(Event::SdkLoginFailed(error.to_string()));
                    }
                    Err(_) => {
                        if !editing {
                            let _ = remove_account_data(&base, &account_id);
                        }
                        let _ = tx.send(Event::SdkLoginFailed("connection timed out".to_owned()));
                    }
                }
            }
            Command::SdkChats => {
                if let Some(session) = sdk.session() {
                    let generation = sdk_generation.load(Ordering::SeqCst);
                    match session.chats().await {
                        Ok(chats) => {
                            let _ = tx.send(Event::SdkChatsReady { generation, chats });
                        }
                        Err(error) => {
                            let _ = tx.send(Event::SdkFailed(error.to_string()));
                        }
                    }
                }
            }
            Command::SdkMessages { chat_id, before } => {
                if let Some(session) = sdk.session() {
                    let generation = sdk_generation.load(Ordering::SeqCst);
                    match session.messages(&chat_id, before.as_deref(), 50).await {
                        Ok(messages) => {
                            let _ = tx.send(Event::SdkMessagesReady {
                                generation,
                                chat_id,
                                messages,
                            });
                        }
                        Err(error) => {
                            let _ = tx.send(Event::SdkTimelineFailed {
                                generation,
                                chat_id,
                                message: error.to_string(),
                            });
                        }
                    }
                }
            }
            Command::SdkSend {
                chat_id,
                body,
                formatted_body,
                reply_to,
                thread_root,
            } => {
                if let Some(session) = sdk.session() {
                    let txn_id = uuid::Uuid::new_v4().to_string();
                    let mut message = ProtocolSendMessage::text(&chat_id, &body, txn_id);
                    message.formatted_body = formatted_body;
                    message.reply_to = reply_to;
                    message.thread_root = thread_root;
                    if let Err(error) = session.send(message).await {
                        let _ = tx.send(Event::SdkFailed(error.to_string()));
                    }
                }
            }
            Command::SdkSendAttachments {
                chat_id,
                thread_root,
                items,
                caption,
                formatted_caption,
                reply_to_event_id,
            } => {
                if let Some(session) = sdk.session() {
                    let total = items.len();
                    let mut attachments = Vec::with_capacity(total);
                    let mut upload_error = None;
                    for (index, item) in items.iter().enumerate() {
                        let path = item.path.to_string_lossy().into_owned();
                        match session.upload(&path, Some(item.mime.as_str())).await {
                            Ok(media) => {
                                let kind = if item.mime.starts_with("image/") {
                                    ProtocolAttachmentKind::Image
                                } else if item.mime.starts_with("video/") {
                                    ProtocolAttachmentKind::Video
                                } else if item.mime.starts_with("audio/") {
                                    ProtocolAttachmentKind::Audio
                                } else {
                                    ProtocolAttachmentKind::File
                                };
                                attachments.push(ProtocolAttachment {
                                    media,
                                    kind,
                                    mime: Some(item.mime.clone()),
                                    name: Some(item.file_name.clone()),
                                    size: Some(item.size_bytes),
                                    width: None,
                                    height: None,
                                    duration_ms: None,
                                    thumbnail: None,
                                });
                                let _ = tx.send(Event::AttachmentUploadProgress {
                                    index,
                                    total,
                                    file_name: item.file_name.clone(),
                                    sent: item.size_bytes,
                                    total_bytes: Some(item.size_bytes),
                                    room_id: chat_id.clone(),
                                    txn_id: String::new(),
                                });
                            }
                            Err(error) => {
                                upload_error = Some(error.to_string());
                                break;
                            }
                        }
                    }
                    if let Some(message) = upload_error {
                        let _ = tx.send(Event::AttachmentUploadFailed { message });
                        continue;
                    }
                    let txn_id = uuid::Uuid::new_v4().to_string();
                    let mut message =
                        ProtocolSendMessage::text(&chat_id, caption.unwrap_or_default(), txn_id);
                    message.formatted_body = formatted_caption;
                    message.reply_to = reply_to_event_id;
                    message.thread_root = thread_root;
                    message.attachments = attachments;
                    if let Err(error) = session.send(message).await {
                        let _ = tx.send(Event::SdkFailed(error.to_string()));
                    }
                }
            }
            Command::SdkEdit {
                chat_id,
                message_id,
                body,
            } => {
                if let Some(session) = sdk.session() {
                    if let Err(error) = session.edit(&chat_id, &message_id, &body).await {
                        let _ = tx.send(Event::SdkFailed(error.to_string()));
                    }
                }
            }
            Command::SdkSetTyping { chat_id, typing } => {
                if let Some(session) = sdk.session() {
                    let _ = session.set_typing(&chat_id, typing).await;
                }
            }
            Command::SdkMarkRead {
                chat_id,
                message_id,
            } => {
                if let Some(session) = sdk.session() {
                    let _ = session.mark_read(&chat_id, &message_id).await;
                }
            }
            Command::SdkReact {
                chat_id,
                message_id,
                key,
                remove,
            } => {
                if let Some(session) = sdk.session() {
                    let result = if remove {
                        session.remove_reaction(&chat_id, &message_id, &key).await
                    } else {
                        session.react(&chat_id, &message_id, &key).await
                    };
                    if let Err(error) = result {
                        let _ = tx.send(Event::SdkFailed(error.to_string()));
                    }
                }
            }
            Command::RemoveAccount { account_id } => {
                let was_active = session.as_ref().is_some_and(|(id, _)| id == &account_id);
                let protocol_was_active = sdk
                    .session()
                    .is_some_and(|active| active.account.id == account_id);
                if protocol_was_active {
                    sdk_generation.fetch_add(1, Ordering::SeqCst);
                }
                sdk.remove_account(&account_id).await;
                if was_active {
                    stop_matrix_session(&mut session, &mut session_guard, &session_generation)
                        .await;
                }
                let mut file = accounts::load_accounts(&base);
                let removed_active = file.active_id.as_deref() == Some(account_id.as_str());
                file.accounts.retain(|a| a.id != account_id);
                if removed_active {
                    file.active_id = file
                        .accounts
                        .iter()
                        .find(|a| a.token_valid)
                        .map(|a| a.id.clone());
                }
                let next_id = file.active_id.clone();
                accounts::save_accounts(&base, &file);
                let _ = remove_account_data(&base, &account_id);
                if !was_active && !protocol_was_active {
                    let _ = tx.send(Event::AccountsChanged);
                    continue;
                }
                let Some(next_id) = next_id else {
                    let _ = tx.send(Event::LoggedOut);
                    continue;
                };
                let next = file.accounts.iter().find(|a| a.id == next_id).cloned();
                if let Some(next) = next
                    && next.protocol != ProtocolKind::Matrix
                {
                    sdk.register_account(SdkAccount {
                        id: next.id.clone(),
                        protocol: next.protocol.clone(),
                        user_id: next.user_id.clone(),
                        store_dir: accounts::account_store_dir(&base, &next.id),
                    });
                    if let Ok(active) = sdk.switch_to(&next.id).await {
                        sdk_generation.fetch_add(1, Ordering::SeqCst);
                        let _ = tx.send(Event::AccountFocused {
                            account_id: active.account.id.clone(),
                            user_id: active.account.user_id.clone(),
                            protocol: active.account.protocol.clone(),
                            capabilities: Some(active.capabilities),
                            route: None,
                            persist_default: true,
                        });
                        let _ = cmd_tx_holder.send(Command::SdkChats);
                        let _ = tx.send(Event::AccountsChanged);
                        continue;
                    }
                }
                let restored = restore_active(
                    &base,
                    &tx,
                    &session_generation,
                    false,
                    &unread_total,
                    &notifications,
                    Some(&next_id),
                    true,
                )
                .await;
                session_guard = restored.as_ref().map(|(_, _, g)| g.clone());
                session = restored.map(|(id, core, _)| (id, core));
                if let Some((id, _)) = &session
                    && let Some(account) = file.accounts.iter().find(|a| a.id == *id)
                {
                    let _ = tx.send(Event::AccountFocused {
                        account_id: account.id.clone(),
                        user_id: account.user_id.clone(),
                        protocol: account.protocol.clone(),
                        capabilities: None,
                        route: None,
                        persist_default: true,
                    });
                    let _ = tx.send(Event::AccountsChanged);
                } else {
                    let _ = tx.send(Event::LoggedOut);
                }
            }
            Command::SignInAgain { account_id } => {
                let was_active = session.as_ref().is_some_and(|(id, _)| id == &account_id);
                let protocol_was_active = sdk
                    .session()
                    .is_some_and(|active| active.account.id == account_id);
                if protocol_was_active {
                    sdk_generation.fetch_add(1, Ordering::SeqCst);
                }
                sdk.remove_account(&account_id).await;
                if was_active {
                    stop_matrix_session(&mut session, &mut session_guard, &session_generation)
                        .await;
                }
                let _ = remove_account_data(&base, &account_id);
                if was_active || protocol_was_active {
                    let _ = tx.send(Event::LoggedOut);
                }
            }
            Command::Logout => {
                if sdk.session().is_some() {
                    sdk_generation.fetch_add(1, Ordering::SeqCst);
                    sdk.disconnect().await;
                }
                session_guard = None;
                session_generation.fetch_add(1, Ordering::SeqCst);
                if let Some((account_id, ref core)) = session.take() {
                    let _ = core.sdk.logout().await;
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
                        file.active_id = file
                            .accounts
                            .iter()
                            .find(|a| a.token_valid)
                            .map(|a| a.id.clone());
                    }
                    accounts::save_accounts(&base, &file);
                    let store_dir = accounts::account_store_dir(&base, &account_id);
                    let parent = store_dir.parent().map(|p| p.to_path_buf());
                    let name = store_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.to_string());
                    if let (Some(parent), Some(name)) = (parent, name) {
                        use game_utils::storage::{FsStorage, Storage};
                        let _ = FsStorage.remove_file(&parent.join(format!("{name}.session.json")));
                        let _ =
                            FsStorage.remove_file(&parent.join(format!("{name}.session.json.bak")));
                    }
                    sages_core::remove_session_file(&store_dir);
                }
                session = None;
                let _ = tx.send(Event::LoggedOut);
            }
        }
    }
}

fn remove_account_data(base: &Path, account_id: &str) -> std::io::Result<()> {
    use game_utils::storage::{FsStorage, Storage};
    let store_dir = accounts::account_store_dir(base, account_id);
    if FsStorage.exists(&store_dir) {
        FsStorage.remove_dir_all(&store_dir)?;
    }
    let parent = store_dir.parent().map(|p| p.to_path_buf());
    let file_name = store_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_string());
    if let (Some(parent), Some(name)) = (parent, file_name) {
        let session = parent.join(format!("{name}.session.json"));
        if FsStorage.exists(&session) {
            FsStorage.remove_file(&session)?;
        }
        let session_bak = parent.join(format!("{name}.session.json.bak"));
        if FsStorage.exists(&session_bak) {
            FsStorage.remove_file(&session_bak)?;
        }
        sages_core::remove_session_file(&store_dir);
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

pub(crate) fn mime_from_extension(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "apng" => "image/apng",
        "tgs" => "application/x-tgsticker",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
    .to_string()
}

#[cfg(not(target_family = "wasm"))]
fn local_thumbnail(path: &str) -> Option<Vec<u8>> {
    if let Ok(image) = image::open(path) {
        return thumbnail_png(image);
    }
    // Extract a local video frame or decode a still format outside the image crate's codecs.
    let output = std::process::Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            path,
            "-frames:v",
            "1",
            "-vf",
            "scale=160:160:force_original_aspect_ratio=increase,crop=160:160",
            "-f",
            "image2pipe",
            "-c:v",
            "png",
            "pipe:1",
        ])
        .output()
        .ok()?;
    (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
}

/// Remove shared files that were never attached to a sent message, so the
/// directory does not grow forever.
#[cfg(not(target_family = "wasm"))]
fn prune_shared_files(dir: &Path) {
    const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = web_time::SystemTime::now();
    for entry in entries.flatten() {
        let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
            continue;
        };
        if now.duration_since(modified).unwrap_or_default() > MAX_AGE {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(target_family = "wasm")]
pub fn attachment_from_picked(path: &crate::platform::PickedFile) -> Option<AttachmentUi> {
    let selection = uuid::Uuid::new_v4();
    Some(AttachmentUi {
        selection,
        path: path.clone(),
        file_name: path.file_name()?.to_string_lossy().into_owned(),
        mime: mime_from_extension(path),
        size_bytes: path.bytes.len() as u64,
        preview_key: format!("local:{selection}"),
        as_sticker: false,
    })
}

#[cfg(not(target_family = "wasm"))]
pub use attachment_from_path as attachment_from_picked;

pub fn attachment_from_path(path: &Path) -> Option<AttachmentUi> {
    let metadata = std::fs::metadata(path).ok()?;
    let file_name = path.file_name()?.to_string_lossy().to_string();
    Some(AttachmentUi {
        selection: uuid::Uuid::new_v4(),
        #[cfg(not(target_family = "wasm"))]
        path: path.to_owned(),
        #[cfg(target_family = "wasm")]
        path: crate::platform::PickedFile {
            name: path.to_owned(),
            bytes: std::fs::read(path).ok()?.into(),
        },
        file_name,
        mime: mime_from_extension(path),
        size_bytes: metadata.len(),
        preview_key: format!(
            "local:{}:{}:{:?}",
            path.display(),
            metadata.len(),
            metadata.modified().ok()
        ),
        as_sticker: false,
    })
}

fn is_preview_candidate(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    #[cfg(target_os = "android")]
    if crate::matrix_links::parse(url).is_some() {
        return false;
    }
    !(lower.contains("matrix.to/#/") || lower.contains("/#/room/") || lower.contains("/#/user/"))
}

fn absolute_preview_url(url: &str) -> String {
    if url.to_ascii_lowercase().starts_with("www.") {
        format!("http://{url}")
    } else {
        url.to_string()
    }
}

fn trim_url_tail(url: &str) -> &str {
    let mut end = url.len();
    while end > 0 {
        let last = url[..end].chars().last().expect("non-empty tail");
        let closer = match last {
            '.' | ',' | ';' | ':' | '!' | '?' => {
                end -= last.len_utf8();
                continue;
            }
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => break,
        };
        let head = &url[..end];
        if head.matches(last).count() > head.matches(closer).count() {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    &url[..end]
}

fn first_anchor_href(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut search = 0;
    while let Some(rel) = lower[search..].find("href") {
        let mut i = search + rel + 4;
        let bytes = html.as_bytes();
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            search = i.max(search + rel + 4);
            continue;
        }
        i += 1;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            search = i;
            continue;
        }
        let start = i + 1;
        let end = html[start..].find(quote as char).map(|e| start + e)?;
        let href = html[start..end]
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'");
        let href = href.trim().to_string();
        let absolute = absolute_preview_url(&href);
        if is_preview_candidate(&absolute) {
            return Some(absolute);
        }
        search = end + 1;
    }
    None
}

pub fn first_link_in(body: &str, formatted_body: Option<&str>) -> Option<String> {
    if let Some(html) = formatted_body
        && html.to_ascii_lowercase().contains("href")
        && let Some(href) = first_anchor_href(html)
    {
        return Some(href);
    }
    let lower = body.to_ascii_lowercase();
    let mut search = 0;
    while search < lower.len() {
        let mut best: Option<usize> = None;
        for pat in ["http://", "https://", "www."] {
            if let Some(rel) = lower[search..].find(pat) {
                let idx = search + rel;
                best = Some(best.map_or(idx, |b: usize| b.min(idx)));
            }
        }
        let start = best?;
        let rest = &body[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"' || c == '\'')
            .unwrap_or(rest.len());
        let absolute = absolute_preview_url(trim_url_tail(&rest[..end]));
        if is_preview_candidate(&absolute) {
            return Some(absolute);
        }
        search = start + 1;
    }
    None
}
