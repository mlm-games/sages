use std::rc::Rc;

use repose_core::prelude::*;

use mages_core::TimelineDiffKind;
use mages_core::MessageEvent;

use repose_core::RenderContext;

use crate::screens::{connect, rooms, timeline};
use crate::store::{Event, QrPhase, Screen, Store};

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

fn clear_login_flow(store: &Store) {
    store.busy.set(false);
    store.sso_in_progress.set(false);
    store.oauth_in_progress.set(false);
    store.qr_phase.set(QrPhase::Idle);
    store.qr_matrix.set(None);
    store.qr_user_code.set(None);
    store.qr_check_code.set(String::new());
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
                store.screen.set(Screen::Rooms);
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
            Event::RoomsReset(items) => store.rooms.set(items),
            Event::RoomListFailed(msg) => store.status.set(Some(msg)),
            Event::TimelineDiff { room_id, diff } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    apply_timeline_diff(&store.messages, diff);
                }
            }
            Event::TimelineFailed(msg) => store.status.set(Some(msg)),
            Event::LoggedOut => {
                clear_login_flow(&store);
                store.reload_accounts();
                store.screen.set(Screen::Connect);
                store.rooms.set(Vec::new());
                store.messages.set(Vec::new());
                store.active_room.set(None);
                store.message_text.set(String::new());
                store.status.set(None);
                store.busy.set(false);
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
        }
    }

    match store.screen.get() {
        Screen::Connect => connect::connect_screen(store.clone()),
        Screen::Rooms => rooms::rooms_screen(store.clone()),
        Screen::Timeline => timeline::timeline_screen(store),
    }
}
