//! Long-running subscription drivers that forward updates into plain channels.
//!
//! The Repose app owns the receivers; the core owns the SDK subscriptions.
//! Nothing crosses an FFI boundary anymore.

use std::sync::Arc;

use crossbeam_channel::Sender;
use futures_util::StreamExt;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk_ui::eyeball_im::Vector;
use matrix_sdk_ui::room_list_service::{RoomListItem, filters};
use tracing::{info, warn};

use crate::CoreClient;
use crate::observe::drive_timeline;
use crate::platform;
use crate::types::{LiveLocationObserver, LiveLocationShareInfo, RoomListEntry, TimelineDiffKind, TimelineObserver};

pub enum RoomListUpdate {
    Reset(Vec<RoomListEntry>),
    Error(String),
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

/// Subscribe to the sliding-sync room list and forward full snapshots.
///
/// Mirrors the old FFI `observe_room_list` loop, with the Kotlin observer
/// replaced by a channel. Ends when the subscription stream closes.
pub async fn run_room_list(
    core: Arc<CoreClient>,
    store_dir: std::path::PathBuf,
    tx: Sender<RoomListUpdate>,
    guard: SessionGuard,
) {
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
        matrix_sdk::sleep::sleep(std::time::Duration::from_millis(200)).await;
    };

    let rls = svc.room_list_service();
    let Ok(all) = rls.all_rooms().await else {
        let _ = tx.send(RoomListUpdate::Error("room list unavailable".into()));
        return;
    };
    let (stream, controller) = all.entries_with_dynamic_adapters(50);
    tokio::pin!(stream);
    controller.set_filter(Box::new(filters::new_filter_non_left()));
    let mut items = Vector::<RoomListItem>::new();
    while let Some(diffs) = stream.next().await {
        if !guard.is_current() {
            return;
        }
        if CoreClient::apply_vector_diff(&mut items, diffs) {
            let snapshot = core.build_room_list_snapshot(&items).await;
            let _ = platform::write_room_list_cache(&store_dir, &snapshot).await;
            if tx.send(RoomListUpdate::Reset(snapshot)).is_err() {
                return;
            }
        }
    }
}

pub enum TimelineUpdate {
    Diff(String, TimelineDiffKind),
    Error(String),
}

pub enum SyncStateUpdate {
    State(crate::types::ConnectionState),
}

/// Subscribe to the sync service state and forward changes for the
/// connection banner. Mirrors the old `observeConnection` observer.
pub async fn run_sync_state(
    core: Arc<CoreClient>,
    tx: Sender<SyncStateUpdate>,
    guard: SessionGuard,
) {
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
        matrix_sdk::sleep::sleep(std::time::Duration::from_millis(200)).await;
    };

    let mut sub = svc.state();
    while let Some(state) = sub.next().await {
        if !guard.is_current() {
            return;
        }
        use matrix_sdk_ui::sync_service::State;
        let mapped = match state {
            State::Idle => crate::types::ConnectionState::Connecting,
            State::Running => crate::types::ConnectionState::Connected,
            State::Terminated => crate::types::ConnectionState::Disconnected,
            State::Error(e) => {
                warn!("sync service error: {e}");
                crate::types::ConnectionState::Disconnected
            }
            State::Offline => crate::types::ConnectionState::Disconnected,
        };
        if tx.send(SyncStateUpdate::State(mapped)).is_err() {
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
        tokio::spawn(async move {
            c.ensure_sync_active().await;
        });
        core.subscribe_room_full_timeline_when_ready(&room_id).await;
    }

    info!(room_id = %room_id, "timeline subscription starting");
    let rid = room_id.as_str().to_owned();
    drive_timeline(tl, &room_id, &me, Arc::new(ChannelObserver(tx, rid, guard))).await;
}
pub async fn run_thread_timeline(
    core: Arc<CoreClient>,
    room_id: String,
    root_event_id: String,
    tx: Sender<TimelineUpdate>,
    guard: SessionGuard,
) {
    use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
    use matrix_sdk_ui::timeline::{RoomExt as _, TimelineFocus};

    let Ok(room_id) = OwnedRoomId::try_from(room_id) else {
        return;
    };
    let Ok(root_event_id) = OwnedEventId::try_from(root_event_id) else {
        return;
    };
    let Some(room) = core.sdk.get_room(&room_id) else {
        return;
    };
    let Ok(timeline) = room
        .timeline_builder()
        .event_filter(crate::timeline_event_filter)
        .with_focus(TimelineFocus::Thread { root_event_id })
        .build()
        .await
    else {
        return;
    };
    let me = core
        .sdk
        .user_id()
        .map(ToString::to_string)
        .unwrap_or_default();
    let key = room_id.to_string();
    drive_timeline(
        Arc::new(timeline),
        &room_id,
        &me,
        Arc::new(ChannelObserver(tx, key, guard)),
    )
    .await;
}

pub enum TypingUpdate {
    Users(String, Vec<String>),
}

/// Subscribe to the room's typing notifications and forward display names.
/// Mirrors the old `observeTypingUsers` observer; ends when the subscription
/// stream closes or the session is replaced.
pub async fn run_typing(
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
    let forwarder = Arc::new(LiveLocationForwarder {
        room_id,
        tx,
        guard,
    });
    core.drive_live_location(&parsed, forwarder).await;
}
