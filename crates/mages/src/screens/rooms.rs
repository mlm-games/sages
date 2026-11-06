use std::rc::Rc;

use repose_core::prelude::*;
use repose_ui::*;
use repose_material::material3::{
    Badge, BadgeConfig, ListItem, ListItemConfig, Surface, SurfaceConfig, TopAppBar, TopAppBarConfig,
};
use repose_ui::lazy::LazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};

use mages_core::RoomListEntry;

use crate::store::Store;

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn latest_preview(room: &RoomListEntry) -> String {
    let Some(latest) = &room.latest_event else {
        return String::new();
    };
    let prefix = match latest.event_type.as_str() {
        "m.sticker" => "[sticker] ",
        "m.room.encrypted" => "[encrypted] ",
        "m.rtc.notification" => "[call] ",
        _ => "",
    };
    match latest.body.as_deref() {
        Some(body) => {
            let mut out = String::with_capacity(body.len().min(120) + prefix.len());
            out.push_str(prefix);
            out.extend(body.chars().take(120));
            out
        }
        None => prefix.trim_end().to_string(),
    }
}

fn room_row(store: Rc<Store>, room: RoomListEntry) -> View {
    let th = theme();
    let initial = room
        .name
        .chars()
        .next()
        .and_then(|c| c.to_uppercase().next())
        .unwrap_or('?');
    let preview = latest_preview(&room);
    let unread = room.notifications;
    let room_id = room.room_id.clone();
    let open_store = store.clone();
    let on_click: Rc<dyn Fn()> = Rc::new(move || open_store.open_room(&room_id));

    ListItem(
        room.name,
        if preview.is_empty() { None } else { Some(preview) },
        None,
        Some(
            Surface(
                SurfaceConfig {
                    color: th.primary_container,
                    content_color: th.on_primary_container,
                    shape_radius: Dp(20.0),
                    ..Default::default()
                },
                || {
                    repose_ui::Text(initial.to_string())
                },
            )
            .modifier(Modifier::new().size(Dp(40.0), Dp(40.0)).align_items(AlignItems::CENTER)),
        ),
        (unread > 0).then(|| Badge(Some(repose_ui::Text(unread.to_string())), BadgeConfig::default())),
        Some(on_click),
        None,
        ListItemConfig::default(),
    )
}

pub fn rooms_screen(store: Rc<Store>) -> View {
    let rooms = store.rooms.get();
    let logout = store.clone();

    let body: View = if rooms.is_empty() {
        Column(
            Modifier::new()
                .fill_max_size()
                .justify_content(JustifyContent::CENTER)
                .align_items(AlignItems::CENTER),
        )
        .child((
            Text("No rooms yet"),
            Text("Rooms appear once sync starts."),
        ))
    } else {
        let scroll = remember_with_key("rooms-list", LazyColumnState::new);
        LazyColumn(
            rooms,
            72.0f32,
            |room: &RoomListEntry| stable_u64(&room.room_id),
            move |room, _| room_row(store.clone(), room),
            LazyColumnConfig {
                state: scroll,
                modifier: Modifier::new().fill_max_size(),
                ..Default::default()
            },
        )
    };

    Column(Modifier::new().fill_max_size()).child((
        TopAppBar(
            Text(crate::l10n::text("rooms")),
            None,
            None,
            vec![
                repose_material::material3::TextButton(
                    Modifier::new(),
                    move || {
                        logout.busy.set(false);
                        logout.status.set(None);
                        logout.rooms.set(Vec::new());
                        logout.messages.set(Vec::new());
                        let _ = logout.commands.send(crate::store::Command::Logout);
                    },
                    repose_material::material3::ButtonConfig::default(),
                    || Text("Sign Out"),
                ),
            ],
            TopAppBarConfig {
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
        ),
        body,
    ))
}
