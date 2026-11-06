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
use tracing::info;

use crate::observe::drive_timeline;
use crate::platform;
use crate::types::{RoomListEntry, TimelineDiffKind, TimelineObserver};
use crate::CoreClient;

pub enum RoomListUpdate {
    Reset(Vec<RoomListEntry>),
    Error(String),
}

/// Subscribe to the sliding-sync room list and forward full snapshots.
///
/// Mirrors the old FFI `observe_room_list` loop, with the Kotlin observer
/// replaced by a channel. Ends when the subscription stream closes.
pub async fn run_room_list(
    core: Arc<CoreClient>,
    store_dir: std::path::PathBuf,
    tx: Sender<RoomListUpdate>,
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

struct ChannelObserver(Sender<TimelineUpdate>, String);

impl TimelineObserver for ChannelObserver {
    fn on_diff(&self, diff: TimelineDiffKind) {
        let _ = self.0.send(TimelineUpdate::Diff(self.1.clone(), diff));
    }

    fn on_error(&self, message: String) {
        let _ = self.0.send(TimelineUpdate::Error(message));
    }
}

/// Subscribe to a room timeline and forward diffs.
///
/// Seeds pagination so at least 20 events are present, then streams updates
/// for as long as the peer keeps the channel open.
pub async fn run_timeline(core: Arc<CoreClient>, room_id: String, tx: Sender<TimelineUpdate>) {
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
    drive_timeline(tl, &room_id, &me, Arc::new(ChannelObserver(tx, rid))).await;
}
