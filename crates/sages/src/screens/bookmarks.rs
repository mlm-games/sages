use std::rc::Rc;

use repose_core::{FontWeight, PaddingValues, prelude::*};
use repose_material::Icon;
use repose_material::material3::{IconButton, IconButtonConfig};
use repose_material::ripple::{RippleConfig, ripple};
use repose_ui::*;

use super::layout::*;
use crate::{
    components::format,
    l10n,
    store::{Bookmark, Command, Store},
    symbols::Symbols,
};

pub fn bookmarks_screen(store: Rc<Store>) -> View {
    let list = store.bookmarks.get();
    let use_24_hour = store.settings.get().use_24_hour_time;
    let th = theme();
    let mut items: Vec<View> = Vec::new();
    if list.is_empty() {
        items.push(crate::components::core::empty_state(
            Icon(Symbols::bookmark)
                .size(Sp(64.0))
                .color(th.on_surface_variant.with_alpha_f32(0.6)),
            l10n::text("bookmarks_empty_title"),
            Some(l10n::text("bookmarks_empty_subtitle")),
            None,
        ));
    }
    for bookmark in list {
        items.push(bookmark_row(store.clone(), &bookmark, use_24_hour));
    }
    page(
        toolbar(&store, l10n::text("bookmarks"), vec![]),
        scrolling(
            "bookmarks:list",
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(crate::components::core::pad_v(Dp(8.0))),
            )
            .with_children(items),
        ),
        None,
    )
}

fn bookmark_row(store: Rc<Store>, bookmark: &Bookmark, use_24_hour: bool) -> View {
    let th = theme();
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
        })
        .filter(|s| !s.is_empty());
    let timestamp = format::format_pinned_timestamp(bookmark.timestamp_ms, use_24_hour);
    let open = store.clone();
    let room = bookmark.room_id.clone();
    let event = bookmark.event_id.clone();
    let remove = store.clone();
    let (remove_room, remove_event) = (bookmark.room_id.clone(), bookmark.event_id.clone());

    let mut lines: Vec<View> = Vec::new();
    if let Some(sender) = sender {
        lines.push(
            Text(sender)
                .type_style(th.typography.label_medium)
                .font_weight(FontWeight::MEDIUM)
                .color(th.primary)
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    lines.push(
        Text(bookmark.preview.clone())
            .type_style(th.typography.body_medium)
            .max_lines(2)
            .overflow_ellipsize(),
    );
    lines.push(
        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
            Text(timestamp)
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant),
            Text(bookmark.room_name.clone())
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant)
                .max_lines(1)
                .overflow_ellipsize(),
        )),
    );

    Row(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            left: Dp(16.0),
            right: Dp(16.0),
            top: Dp(8.0),
            bottom: Dp(8.0),
        })
        .align_items(AlignItems::CENTER)
        .indication(ripple(RippleConfig::default()))
        .clickable()
        .on_click(move || open.focus_room_event(&room, Some(event.clone()))))
    .child((
        Icon(Symbols::bookmark_filled)
            .size(Sp(24.0))
            .color(th.primary),
        Box(Modifier::new().width(Dp(12.0))),
        Column(
            Modifier::new()
                .weight(1.0)
                .justify_content(JustifyContent::CENTER),
        )
        .with_children(lines),
        IconButton(
            Icon(Symbols::delete)
                .size(Sp(24.0))
                .color(th.on_surface_variant),
            move || {
                let _ = remove.commands.send(Command::RemoveBookmark {
                    room_id: remove_room.clone(),
                    event_id: remove_event.clone(),
                });
            },
            IconButtonConfig::default(),
        )
        .semantics(Semantics::new(Role::Button).with_label(l10n::text("remove_bookmark"))),
    ))
}
