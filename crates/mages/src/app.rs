use std::rc::Rc;

use repose_core::prelude::*;

use mages_core::TimelineDiffKind;
use mages_core::MessageEvent;
use mages_core::ConnectionState;

use repose_core::RenderContext;
use repose_material::material3::{SnackbarDuration, show_simple_snackbar};
use repose_ui::overlay::SnackbarController;

use crate::screens::{connect, placeholders, rooms, timeline};
use crate::store::{Event, QrPhase, Route, Store};

fn apply_timeline_diff(messages: &Signal<Vec<MessageEvent>>, diff: TimelineDiffKind) {
    let mut items = messages.get();
    match diff {
        TimelineDiffKind::Reset { values } => items = values,
        TimelineDiffKind::Append { values } => items.extend(values),
        TimelineDiffKind::PushBack { value } => items.push(value),
        TimelineDiffKind::PushFront { value } => items.insert(0, value),
        TimelineDiffKind::PopBack => {
            items.pop();
        }
        TimelineDiffKind::PopFront => {
            if !items.is_empty() {
                items.remove(0);
            }
        }
        TimelineDiffKind::Truncate { length } => items.truncate(length as usize),
        TimelineDiffKind::Clear => items.clear(),
        TimelineDiffKind::UpdateByItemId { item_id, value }
        | TimelineDiffKind::UpsertByItemId { item_id, value } => {
            if let Some(existing) = items.iter_mut().find(|m| m.item_id == item_id) {
                *existing = value;
            } else {
                items.push(value);
            }
        }
        TimelineDiffKind::RemoveByItemId { item_id } => {
            items.retain(|m| m.item_id != item_id)
        }
    }
    messages.set(items);
}

pub fn show_snackbar(message: String) {
    let controller = SnackbarController::ambient();
    show_simple_snackbar(&controller, message, None, None, SnackbarDuration::Short.to_millis());
}

fn clear_login_flow(store: &Store) {
    store.busy.set(false);
    store.sso_in_progress.set(false);
    store.oauth_in_progress.set(false);
    store.qr_phase.set(QrPhase::Idle);
    store.qr_matrix.set(None);
    store.qr_user_code.set(None);
    store.qr_check_code.set(String::new());
}

fn connection_banner(state: &ConnectionState) -> Option<ConnectionState> {
    match state {
        ConnectionState::Disconnected | ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => {
            Some(state.clone())
        }
        ConnectionState::Connected | ConnectionState::Syncing => None,
    }
}

pub fn root_view(store: Rc<Store>, render_cx: &RenderContext) -> View {
    store.set_render_cx(render_cx.clone());
    while let Ok(evt) = store.events.try_recv() {
        match evt {
            Event::Connected { user_id, restored } => {
                log::info!("connected as {user_id} (restored={restored})");
                clear_login_flow(&store);
                store.password.set(String::new());
                store.status.set(None);
                store.adding_account.set(false);
                store.reload_accounts();
                store.rooms_loading.set(true);
                store.rooms.set(Vec::new());
                store.messages.set(Vec::new());
                store.active_room.set(None);
                store.parent_spaces.set(std::collections::HashMap::new());
                store.room_heroes.set(std::collections::HashMap::new());
                store.offline_banner.set(None);
                store.nav.set(vec![Route::Rooms]);
            }
            Event::LoginFailed(msg) => {
                clear_login_flow(&store);
                store.reload_accounts();
                store.status.set(Some(msg));
            }
            Event::HomeserverDetails(details) => {
                store.checking_server.set(false);
                store.homeserver_details.set(Some(details));
            }
            Event::HomeserverProbeFailed(msg) => {
                store.checking_server.set(false);
                store.homeserver_details.set(None);
                store.status.set(Some(msg));
            }
            Event::RoomsReset(items) => {
                store.rooms_loading.set(false);
                let ids: Vec<String> = items.iter().map(|r| r.room_id.clone()).collect();
                store.rooms.set(items);
                store.maybe_fetch_room_meta(&ids);
            }
            Event::RoomListFailed(msg) => {
                store.rooms_loading.set(false);
                show_snackbar(msg);
            }
            Event::TimelineDiff { room_id, diff } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    apply_timeline_diff(&store.messages, diff);
                    let me = store.active_user_id();
                    if let Some(me) = me {
                        let snapshot = store.messages.get();
                        if let Some(last_own) = snapshot.iter().rev().find(|m| m.sender == me && matches!(m.send_state, Some(mages_core::SendState::Sent))) {
                            store.maybe_fetch_seen_by(&room_id, &last_own.event_id);
                        }
                    }
                }
            }
            Event::TimelineFailed(msg) => {
                show_snackbar(msg);
            }
            Event::LoggedOut => {
                clear_login_flow(&store);
                store.reload_accounts();
                store.rooms.set(Vec::new());
                store.messages.set(Vec::new());
                store.active_room.set(None);
                store.message_text.set(String::new());
                store.status.set(None);
                store.busy.set(false);
                store.rooms_loading.set(true);
                store.parent_spaces.set(std::collections::HashMap::new());
                store.room_heroes.set(std::collections::HashMap::new());
                store.offline_banner.set(None);
                store.nav.set(Vec::new());
            }
            Event::QrReady(matrix) => {
                store.qr_phase.set(QrPhase::Ready);
                store.qr_matrix.set(Some(matrix));
            }
            Event::QrScanned => {
                store.qr_phase.set(QrPhase::Scanned);
                store.qr_matrix.set(None);
            }
            Event::QrWaitingForToken { user_code } => {
                store.qr_phase.set(QrPhase::WaitingForToken);
                store.qr_user_code.set(Some(user_code));
            }
            Event::QrSyncingSecrets => {
                store.qr_phase.set(QrPhase::SyncingSecrets);
            }
            Event::ImageLoaded { key, bytes } => {
                let handle = render_cx.image_from_encoded(bytes, true);
                store.image_loaded(key, handle);
            }
            Event::ImageFailed { key } => {
                store.finish_image(key);
            }
            Event::QrFailed(msg) => {
                clear_login_flow(&store);
                store.status.set(Some(msg));
            }
            Event::SyncStateChanged(state) => {
                let banner = connection_banner(&state);
                if banner.is_some() && store.rooms.get().is_empty() {
                    store.rooms_loading.set(false);
                }
                store.offline_banner.set(banner);
            }
            Event::RoomActionFailed(msg) => {
                show_snackbar(msg);
            }
            Event::ParentSpacesReady(map) => {
                store.parent_spaces.set(map);
            }
            Event::RoomHeroesReady(map) => {
                store.room_heroes.set(map);
            }
            Event::AliasCheckResult { generation, state } => {
                if store.alias_generation_matches(generation) {
                    store.alias_check.set(state);
                }
            }
            Event::RoomCreated { room_id } => {
                store.create_room_busy.set(false);
                store.create_room_open.set(false);
                store.create_room_error.set(None);
                store.alias_check.set(crate::store::AliasCheckState::Unknown);
                store.open_room(&room_id, None);
            }
            Event::RoomCreateFailed(msg) => {
                store.create_room_busy.set(false);
                store.create_room_error.set(Some(msg));
            }
            Event::AccountsChanged => {
                store.reload_accounts();
            }
            Event::InviterReady { room_id, name } => {
                if let Some(decline) = store.decline_invite.get() {
                    if decline.room_id == room_id {
                        store.decline_invite.set(Some(crate::store::DeclineInviteUi {
                            inviter_name: name,
                            ..decline
                        }));
                    }
                }
            }
            Event::InviteActionDone { success, message } => {
                if success {
                    store.decline_invite.set(None);
                } else {
                    if let Some(decline) = store.decline_invite.get() {
                        store.decline_invite.set(Some(crate::store::DeclineInviteUi {
                            is_loading: false,
                            ..decline
                        }));
                    }
                    if let Some(msg) = message {
                        show_snackbar(msg);
                    }
                }
            }
            Event::SeenByReady { event_id, entries } => {
                if store
                    .read_receipts
                    .get()
                    .as_ref()
                    .is_some_and(|r| r.event_id == event_id)
                {
                    store.read_receipts.set(Some(crate::store::ReadReceiptsUi { event_id, entries }));
                }
            }
            Event::SeenByFailed { event_id } => {
                store.clear_seen_by_fetched(&event_id);
                if store
                    .read_receipts
                    .get()
                    .as_ref()
                    .is_some_and(|r| r.event_id == event_id)
                {
                    store.read_receipts.set(None);
                }
            }
            Event::TypingUsers { room_id, users } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.typing_users.set(users);
                }
            }
            Event::PinnedReady { room_id, ids } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.pinned_ids.set(ids.clone());
                }
                let known = store.pinned_details.get();
                for id in ids {
                    if !known.contains_key(&id) {
                        let _ = store.commands.send(crate::store::Command::FetchEventDetails {
                            room_id: room_id.clone(),
                            event_id: id.clone(),
                            key: id,
                        });
                    }
                }
            }
            Event::PinnedFailed(_) => {}
            Event::PinFailed(msg) => show_snackbar(msg),
            Event::EventDetailsReady { key, event } => {
                let mut map = store.pinned_details.get();
                map.insert(key, event);
                store.pinned_details.set(map);
            }
            Event::AttachmentDownloaded { key, path, open_when_ready } => {
                store.attachment_busy.set(None);
                if open_when_ready {
                    let _ = open::that_detached(&path);
                } else if store.take_voice_pending().as_deref() == Some(key.as_str()) {
                    let _ = store.commands.send(crate::store::Command::PlayVoice {
                        event_id: key,
                        path,
                    });
                }
            }
            Event::AttachmentDownloadFailed { .. } => {
                store.attachment_busy.set(None);
                show_snackbar(crate::l10n::text("download_failed"));
            }
            Event::VoiceTick { event_id, position_ms } => {
                store.voice_playing.set(Some(event_id));
                store.voice_position.set(position_ms);
            }
            Event::VoiceEnded => {
                store.voice_playing.set(None);
                store.voice_position.set(0);
            }
            Event::MutationDone => {
                show_snackbar(crate::l10n::text("content_reported"));
            }
        }
    }

    match store.current_route() {
        None => connect::connect_screen(store),
        Some(Route::Rooms) => rooms::rooms_screen(store),
        Some(Route::Room { .. }) => timeline::timeline_screen(store),
        Some(route) => placeholders::placeholder_screen(store, route),
    }
}
