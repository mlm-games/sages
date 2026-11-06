use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::set_theme_default;

use mages_core::TimelineDiffKind;
use mages_core::MessageEvent;

use crate::screens::{connect, rooms, timeline};
use crate::store::{Event, Screen, Store};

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

pub fn root_view(store: Rc<Store>) -> View {
    set_theme_default(Theme::default());

    while let Ok(evt) = store.events.try_recv() {
        match evt {
            Event::Connected { .. } => {
                store.busy.set(false);
                store.status.set(None);
                store.password.set(String::new());
                store.screen.set(Screen::Rooms);
            }
            Event::LoginFailed(msg) => {
                store.busy.set(false);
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
                store.screen.set(Screen::Connect);
                store.rooms.set(Vec::new());
                store.messages.set(Vec::new());
                store.active_room.set(None);
                store.message_text.set(String::new());
                store.status.set(None);
                store.busy.set(false);
            }
        }
    }

    match store.screen.get() {
        Screen::Connect => connect::connect_screen(store.clone()),
        Screen::Rooms => rooms::rooms_screen(store.clone()),
        Screen::Timeline => timeline::timeline_screen(store),
    }
}
