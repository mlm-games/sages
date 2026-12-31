//! Long-running subscription drivers that forward updates into plain channels.
//!
//! The Repose app owns the receivers; the core owns the SDK subscriptions.
//! Nothing crosses an FFI boundary anymore.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use web_time::Duration;

use crossbeam_channel::Sender;
use futures_util::StreamExt;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk_ui::eyeball_im::Vector;
use matrix_sdk_ui::room_list_service::{RoomListItem, filters};
use tracing::{info, warn};

use crate::CoreClient;
use crate::observe::drive_timeline;
use crate::platform;
use crate::types::{
    LiveLocationObserver, LiveLocationShareInfo, RoomListEntry, TimelineDiffKind, TimelineObserver,
};

pub enum RoomListUpdate {
    Cached(Vec<RoomListEntry>),
    Reset(Vec<RoomListEntry>),
    Error(String),
}

#[derive(Clone, Default)]
pub struct RoomListPagination {
    tx: Arc<Mutex<(u64, Option<tokio::sync::mpsc::UnboundedSender<usize>>)>>,
    next_token: Arc<AtomicU64>,
}

impl RoomListPagination {
    pub fn channel(&self) -> (u64, tokio::sync::mpsc::UnboundedReceiver<usize>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let token = self.next_token.fetch_add(1, Ordering::Relaxed) + 1;
        *self.tx.lock().unwrap_or_else(|error| error.into_inner()) = (token, Some(tx));
        (token, rx)
    }

    pub fn clear_if_token(&self, token: u64) {
        let mut guard = self.tx.lock().unwrap_or_else(|error| error.into_inner());
        if guard.0 == token {
            guard.1 = None;
        }
    }

    pub fn request_pages(&self, pages: usize) -> bool {
        let guard = self.tx.lock().unwrap_or_else(|error| error.into_inner());
        guard.1.as_ref().is_some_and(|tx| tx.send(pages).is_ok())
    }
}

struct PaginationTokenGuard<'a>(&'a RoomListPagination, u64);

impl Drop for PaginationTokenGuard<'_> {
    fn drop(&mut self) {
        self.0.clear_if_token(self.1);
    }
}

/// Invalidates all drivers of a previous session; checked before forwarding
/// each update so a stale session's events never reach the UI.
#[derive(Clone)]
pub struct SessionGuard {
    generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    id: u64,
}

impl SessionGuard {
    pub fn new(generation: std::sync::Arc<std::sync::atomic::AtomicU64>, id: u64) -> Self {
        Self { generation, id }
    }

    pub fn is_current(&self) -> bool {
        self.generation.load(std::sync::atomic::Ordering::SeqCst) == self.id
    }
}

fn restart_backoff(attempt: u32) -> Duration {
    let shift = attempt.min(5);
    Duration::from_millis(200u64 << shift).min(Duration::from_secs(5))
}

/// Subscribe to the sliding-sync room list and forward full snapshots.
///
/// Mirrors the old FFI `observe_room_list` loop, with the Kotlin observer
/// replaced by a channel. Restarts the subscription when its stream ends
/// (e.g. after the sync service drops offline) until the session is replaced
/// or the receiver goes away.
pub async fn run_room_list(
    core: Arc<CoreClient>,
    store_dir: std::path::PathBuf,
    tx: Sender<RoomListUpdate>,
    guard: SessionGuard,
    pagination: &RoomListPagination,
) {
    let mut attempt = 0u32;
    loop {
        if !guard.is_current() {
            return;
        }
        run_room_list_once(
            core.clone(),
            store_dir.clone(),
            tx.clone(),
            guard.clone(),
            attempt == 0,
            pagination,
        )
        .await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}

async fn run_room_list_once(
    core: Arc<CoreClient>,
    store_dir: std::path::PathBuf,
    tx: Sender<RoomListUpdate>,
    guard: SessionGuard,
    send_cached: bool,
    pagination: &RoomListPagination,
) {
    if send_cached {
        let cached = platform::load_room_list_cache(&store_dir).await;
        if !guard.is_current()
            || (!cached.is_empty() && tx.send(RoomListUpdate::Cached(cached)).is_err())
        {
            return;
        }
    }
    core.ensure_sync_service().await;
    let svc = loop {
        if let Some(s) = core
            .sync_service
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned()
        {
            break s;
        }
        matrix_sdk::sleep::sleep(Duration::from_millis(200)).await;
    };

    let rls = svc.room_list_service();
    let Ok(all) = rls.all_rooms().await else {
        let _ = tx.send(RoomListUpdate::Error("room list unavailable".into()));
        return;
    };
    let (stream, controller) = all.entries_with_dynamic_adapters(20);
    tokio::pin!(stream);
    controller.set_filter(Box::new(filters::new_filter_non_left()));
    let (token, mut page_rx) = pagination.channel();
    let _pagination_guard = PaginationTokenGuard(pagination, token);
    for _ in 0..3 {
        controller.add_one_page();
    }
    let mut items = Vector::<RoomListItem>::new();
    loop {
        if !guard.is_current() {
            return;
        }
        tokio::select! {
            Some(pages) = page_rx.recv() => {
                for _ in 0..pages.min(6) {
                    controller.add_one_page();
                }
            }
            Some(diffs) = stream.next() => {
                if CoreClient::apply_vector_diff(&mut items, diffs) {
                    let snapshot = core.build_room_list_snapshot(&items).await;
                    let _ = platform::write_room_list_cache(&store_dir, &snapshot).await;
                    if tx.send(RoomListUpdate::Reset(snapshot)).is_err() {
                        return;
                    }
                }
            }
            else => break,
        }
    }
}

pub enum TimelineUpdate {
    Diff(String, TimelineDiffKind),
    Error(String),
}

pub enum SyncStateUpdate {
    State(crate::types::ConnectionState),
    SendingPaused(SessionGuard),
    TotalUnread(u64),
    InvitesBlocked(bool),
    MediaPreviews(crate::types::MediaPreviewMode),
    ImagePacksChanged,
}

pub fn observe_send_queue(core: &CoreClient, tx: Sender<SyncStateUpdate>, guard: SessionGuard) {
    let Some(mut errors) = core
        .queue_errors
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        return;
    };
    let _ = crate::task_spawn::spawn_detached(async move {
        use tokio::sync::broadcast::error::RecvError;
        while guard.is_current() {
            match errors.recv().await {
                Ok(error) if error.is_recoverable => {
                    if !guard.is_current()
                        || tx
                            .send(SyncStateUpdate::SendingPaused(guard.clone()))
                            .is_err()
                    {
                        return;
                    }
                }
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}

pub async fn run_account_data(
    core: Arc<CoreClient>,
    tx: Sender<SyncStateUpdate>,
    guard: SessionGuard,
) {
    let mut attempt = 0u32;
    loop {
        if !guard.is_current() {
            return;
        }
        run_account_data_once(core.clone(), tx.clone(), guard.clone()).await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}

async fn run_account_data_once(
    core: Arc<CoreClient>,
    tx: Sender<SyncStateUpdate>,
    guard: SessionGuard,
) {
    use matrix_sdk::ruma::events::{
        GlobalAccountDataEvent, image_pack::rooms::ImagePackRoomsEventContent,
        invite_permission_config::InvitePermissionAction,
    };

    let account = core.sdk.account();
    let (invites, previews) = tokio::join!(
        account.observe_invite_permission_config(),
        account.observe_media_preview_config(),
    );
    let Ok((initial_invites, invites)) = invites else {
        return;
    };
    let Ok((initial_previews, previews)) = previews else {
        return;
    };
    let pack_handler = core
        .sdk
        .observe_events::<GlobalAccountDataEvent<ImagePackRoomsEventContent>, ()>();
    let mut packs = pack_handler.subscribe();
    let invites = futures_util::stream::iter(initial_invites).chain(invites);
    let previews = futures_util::stream::iter(initial_previews).chain(previews);
    tokio::pin!(invites, previews);
    while guard.is_current() {
        let update = tokio::select! {
            Some(invites) = invites.next() => SyncStateUpdate::InvitesBlocked(
                matches!(invites.default_action, Some(InvitePermissionAction::Block)),
            ),
            Some(previews) = previews.next() => SyncStateUpdate::MediaPreviews(
                crate::core::media_preview_mode(previews.media_previews.as_ref()),
            ),
            Some(_) = packs.next() => SyncStateUpdate::ImagePacksChanged,
            else => break,
        };
        if !guard.is_current() || tx.send(update).is_err() {
            break;
        }
    }
}

pub enum RoomPolicyUpdate {
    Permissions(crate::types::RoomActionState),
    Retention(Option<u64>),
    ReadMarkersChanged,
}

pub async fn run_room_receipts(
    core: Arc<CoreClient>,
    room_id: &str,
    tx: Sender<RoomPolicyUpdate>,
    guard: SessionGuard,
) {
    let Ok(rid) = OwnedRoomId::try_from(room_id) else {
        return;
    };
    let mut attempt = 0;
    while guard.is_current() {
        let changes = core.receipts_changed_stream(&rid).await;
        let mut changes = changes.map(Box::pin);
        loop {
            if !guard.is_current() || tx.send(RoomPolicyUpdate::ReadMarkersChanged).is_err() {
                return;
            }
            let Some(stream) = &mut changes else { break };
            if stream.next().await.is_none() {
                break;
            }
            attempt = 0;
        }
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
        attempt = attempt.saturating_add(1);
    }
}

pub async fn run_room_policy(
    core: Arc<CoreClient>,
    room_id: &str,
    tx: Sender<RoomPolicyUpdate>,
    guard: SessionGuard,
) {
    let mut attempt = 0u32;
    loop {
        if !guard.is_current() {
            return;
        }
        run_room_policy_once(core.clone(), room_id, tx.clone(), guard.clone()).await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}

async fn run_room_policy_once(
    core: Arc<CoreClient>,
    room_id: &str,
    tx: Sender<RoomPolicyUpdate>,
    guard: SessionGuard,
) {
    use matrix_sdk::ruma::events::StateEventType;

    let Some(room) = core.room(room_id) else {
        return;
    };
    let powers = room.subscribe_to_state_events(StateEventType::RoomPowerLevels);
    let retention = room.subscribe_to_effective_retention();
    tokio::pin!(powers, retention);
    while guard.is_current() {
        let update = tokio::select! {
            Some(update) = powers.next() => {
                if update.is_err() { continue; }
                let Ok(permissions) = core.room_action_state(room_id.to_owned()).await else { continue };
                RoomPolicyUpdate::Permissions(permissions)
            }
            Some(update) = retention.next() => RoomPolicyUpdate::Retention(
                update.and_then(|retention| retention.max_lifetime())
                    .and_then(|duration| duration.as_millis().try_into().ok()),
            ),
            else => break,
        };
        if !guard.is_current() || tx.send(update).is_err() {
            break;
        }
    }
}

/// Subscribe to the sync service state and forward changes for the
/// connection banner. Mirrors the old `observeConnection` observer.
/// Restarts when its streams end until the session is replaced.
pub async fn run_sync_state(
    core: Arc<CoreClient>,
    tx: Sender<SyncStateUpdate>,
    guard: SessionGuard,
) {
    let mut attempt = 0u32;
    loop {
        if !guard.is_current() {
            return;
        }
        run_sync_state_once(core.clone(), tx.clone(), guard.clone()).await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}

async fn run_sync_state_once(
    core: Arc<CoreClient>,
    tx: Sender<SyncStateUpdate>,
    guard: SessionGuard,
) {
    core.ensure_sync_service().await;
    let svc = loop {
        if !guard.is_current() {
            return;
        }
        if let Some(s) = core
            .sync_service
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned()
        {
            break s;
        }
        matrix_sdk::sleep::sleep(Duration::from_millis(200)).await;
    };

    let mut sub = svc.state();
    let unread = core
        .sdk
        .observe_total_unread_notifications(Duration::from_millis(250));
    tokio::pin!(unread);
    while guard.is_current() {
        let update = tokio::select! {
            Some(state) = sub.next() => {
                use crate::types::ConnectionState;
                use matrix_sdk_ui::sync_service::State;
                let state = match state {
                    State::Idle => ConnectionState::Connecting,
                    State::Running => ConnectionState::Connected,
                    State::Terminated | State::Offline => ConnectionState::Disconnected,
                    State::Error(error) => {
                        warn!("sync service error: {error}");
                        ConnectionState::Disconnected
                    }
                };
                SyncStateUpdate::State(state)
            }
            Some(count) = unread.next() => SyncStateUpdate::TotalUnread(count),
            else => break,
        };
        if !guard.is_current() || tx.send(update).is_err() {
            return;
        }
    }
}

struct ChannelObserver(Sender<TimelineUpdate>, String, SessionGuard);

impl TimelineObserver for ChannelObserver {
    fn on_diff(&self, diff: TimelineDiffKind) {
        if self.2.is_current() {
            let _ = self.0.send(TimelineUpdate::Diff(self.1.clone(), diff));
        }
    }

    fn on_error(&self, message: String) {
        if self.2.is_current() {
            let _ = self.0.send(TimelineUpdate::Error(message));
        }
    }
}

/// Subscribe to a room timeline and forward diffs.
///
/// Seeds pagination so at least 20 events are present, then streams updates
/// for as long as the peer keeps the channel open.
pub async fn run_timeline(
    core: Arc<CoreClient>,
    room_id: String,
    tx: Sender<TimelineUpdate>,
    guard: SessionGuard,
) {
    let Ok(room_id) = OwnedRoomId::try_from(room_id) else {
        let _ = tx.send(TimelineUpdate::Error("invalid room id".into()));
        return;
    };
    let me = core
        .sdk
        .user_id()
        .map(|u| u.to_string())
        .unwrap_or_default();

    let Some(tl) = core.timeline_mgr.timeline_for(&room_id).await else {
        let _ = tx.send(TimelineUpdate::Error("timeline unavailable".into()));
        return;
    };

    {
        let c = core.clone();
        let _ = crate::task_spawn::spawn_detached(async move {
            c.ensure_sync_active().await;
        });
        core.subscribe_room_full_timeline_when_ready(&room_id).await;
    }

    info!(room_id = %room_id, "timeline subscription starting");
    let rid = room_id.as_str().to_owned();
    let mut attempt = 0u32;
    loop {
        drive_timeline(
            tl.clone(),
            &room_id,
            &me,
            Arc::new(ChannelObserver(tx.clone(), rid.clone(), guard.clone())),
            true,
        )
        .await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        warn!(room_id = %room_id, "timeline stream ended; resubscribing");
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}
pub async fn run_thread_timeline(
    core: Arc<CoreClient>,
    room_id: String,
    root_event_id: String,
    tx: Sender<TimelineUpdate>,
    guard: SessionGuard,
) {
    let Ok(room_id) = OwnedRoomId::try_from(room_id) else {
        let _ = tx.send(TimelineUpdate::Error("invalid room id".into()));
        return;
    };
    let Ok(root) = matrix_sdk::ruma::OwnedEventId::try_from(root_event_id) else {
        let _ = tx.send(TimelineUpdate::Error("invalid thread root".into()));
        return;
    };
    let _subscription = core.timeline_mgr.subscribe_thread(&room_id, &root);
    let Some(timeline) = core.timeline_mgr.thread_timeline_for(&room_id, &root).await else {
        let _ = tx.send(TimelineUpdate::Error("thread timeline unavailable".into()));
        return;
    };
    let me = core
        .sdk
        .user_id()
        .map(ToString::to_string)
        .unwrap_or_default();
    let key = room_id.to_string();
    let mut attempt = 0u32;
    loop {
        drive_timeline(
            timeline.clone(),
            &room_id,
            &me,
            Arc::new(ChannelObserver(tx.clone(), key.clone(), guard.clone())),
            false,
        )
        .await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}

pub enum TypingUpdate {
    Users(String, Vec<String>),
}

/// Subscribe to the room's typing notifications and forward display names.
/// Mirrors the old `observeTypingUsers` observer; restarts when the
/// subscription stream closes, until the session is replaced.
pub async fn run_typing(
    core: Arc<CoreClient>,
    room_id: String,
    tx: Sender<TypingUpdate>,
    guard: SessionGuard,
) {
    let mut attempt = 0u32;
    loop {
        if !guard.is_current() {
            return;
        }
        run_typing_once(core.clone(), room_id.clone(), tx.clone(), guard.clone()).await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}

async fn run_typing_once(
    core: Arc<CoreClient>,
    room_id: String,
    tx: Sender<TypingUpdate>,
    guard: SessionGuard,
) {
    let Ok(room_id_parsed) = OwnedRoomId::try_from(room_id.as_str()) else {
        return;
    };
    let Some((subscription_guard, stream)) = core.typing_stream(&room_id_parsed).await else {
        return;
    };
    tokio::pin!(stream);
    while let Some(users) = stream.next().await {
        if !guard.is_current() {
            return;
        }
        if tx
            .send(TypingUpdate::Users(room_id.clone(), users))
            .is_err()
        {
            return;
        }
    }
    drop(subscription_guard);
}

/// Live-location shares forwarded as a full snapshot on every change.
pub struct LiveLocationUpdate {
    pub room_id: String,
    pub shares: Vec<LiveLocationShareInfo>,
}

struct LiveLocationForwarder {
    room_id: String,
    tx: Sender<LiveLocationUpdate>,
    guard: SessionGuard,
}

impl LiveLocationObserver for LiveLocationForwarder {
    fn on_update(&self, shares: Vec<LiveLocationShareInfo>) {
        if self.guard.is_current()
            && self
                .tx
                .send(LiveLocationUpdate {
                    room_id: self.room_id.clone(),
                    shares,
                })
                .is_err()
        {
            // Receiver gone; the driver will end on the next stream event.
        }
    }
}

pub async fn run_live_location(
    core: Arc<CoreClient>,
    room_id: String,
    tx: Sender<LiveLocationUpdate>,
    guard: SessionGuard,
) {
    let Ok(parsed) = OwnedRoomId::try_from(room_id.as_str()) else {
        return;
    };
    let mut attempt = 0u32;
    loop {
        if !guard.is_current() {
            return;
        }
        let forwarder = Arc::new(LiveLocationForwarder {
            room_id: room_id.clone(),
            tx: tx.clone(),
            guard: guard.clone(),
        });
        core.drive_live_location(&parsed, forwarder).await;
        if !guard.is_current() {
            return;
        }
        attempt = attempt.saturating_add(1);
        matrix_sdk::sleep::sleep(restart_backoff(attempt)).await;
    }
}
