use std::rc::Rc;

use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::ListItem;
use repose_ui::*;

use super::layout::*;
use crate::{
    components::{core::icon_button, format},
    l10n,
    store::{Bookmark, Command, Store},
    symbols::Symbols,
};

pub fn bookmarks_screen(store: Rc<Store>) -> View {
    let list = store.bookmarks.get();
    let use_24_hour = store.settings.get().use_24_hour_time;
    let mut items: Vec<View> = Vec::new();
    if store.bookmarks_loading.get() && list.is_empty() {
        items.push(loading());
    } else if list.is_empty() {
        items.push(crate::components::core::empty_state(
            Icon(Symbols::bookmark)
                .size(Sp(64.0))
                .color(theme().on_surface_variant),
            l10n::text("bookmarks_empty_title"),
            Some(l10n::text("bookmarks_empty_subtitle")),
            None,
        ));
    }
    for bookmark in list {
        let sender = bookmark
            .sender
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| {
                s.strip_prefix('@')
                    .unwrap_or(s)
                    .split(':')
                    .next()
                    .unwrap_or(s)
                    .to_string()
            });
        let timestamp = format::format_pinned_timestamp(bookmark.timestamp_ms, use_24_hour);
        let supporting = format!("{timestamp} · {}", bookmark.room_name);
        let open = store.clone();
        let room = bookmark.room_id.clone();
        let event = bookmark.event_id.clone();
        let remove = store.clone();
        let (remove_room, remove_event) = (bookmark.room_id.clone(), bookmark.event_id.clone());
        items.push(ListItem(
            bookmark.preview.clone(),
            Some(supporting),
            sender,
            Some(
                Icon(Symbols::bookmark)
                    .size(Sp(24.0))
                    .color(theme().primary),
            ),
            Some(icon_button(Symbols::delete, move || {
                let _ = remove.commands.send(Command::RemoveBookmark {
                    room_id: remove_room.clone(),
                    event_id: remove_event.clone(),
                });
            })),
            Some(Rc::new(move || {
                open.focus_room_event(&room, Some(event.clone()))
            })),
            None,
            Default::default(),
        ));
    }
    page(
        toolbar(&store, l10n::text("bookmarks"), vec![]),
        scrolling("bookmarks:list", super::layout::rows(items)),
        None,
    )
}
