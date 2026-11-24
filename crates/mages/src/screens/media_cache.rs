use std::rc::Rc;

use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::ListItem;
use repose_ui::*;

use super::layout::*;
use crate::{
    components::{core::icon_button, format},
    l10n,
    store::{Command, Store},
    symbols::Symbols,
};

pub fn media_cache_screen(store: Rc<Store>) -> View {
    let media = store.media_items.get();
    let total: u64 = media.iter().map(|item| item.size).sum();
    let mut items: Vec<View> = vec![section("media_cache")];
    items.push(ListItem(
        l10n::text("media_cache"),
        Some(format::format_bytes(total)),
        None,
        Some(Icon(Symbols::folder_open).size(Sp(22.0))),
        None,
        None,
        None,
        Default::default(),
    ));

    for (kind, label) in [
        ("image", "media_cache_images"),
        ("video", "media_cache_videos"),
        ("audio", "media_cache_audio"),
        ("file", "media_cache_other"),
    ] {
        let matching: Vec<_> = media.iter().filter(|item| item.kind == kind).collect();
        if matching.is_empty() {
            continue;
        }
        let bytes: u64 = matching.iter().map(|item| item.size).sum();
        let clear = store.clone();
        let clear_kind = kind.to_string();
        items.push(
            Row(Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::SPACE_BETWEEN))
            .child((
                section(label),
                icon_button(Symbols::delete, move || {
                    let _ = clear.commands.send(Command::ClearMediaType {
                        kind: clear_kind.clone(),
                    });
                }),
            )),
        );
        items.push(
            Text(format::format_bytes(bytes))
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant)
                .modifier(
                    Modifier::new()
                        .padding_values(crate::components::core::pad_hv(Dp(16.0), Dp::ZERO)),
                ),
        );
        for item in matching {
            let clear = store.clone();
            let uris = vec![item.uri.clone()];
            items.push(ListItem(
                item.body.clone(),
                Some(format::format_bytes(item.size)),
                None,
                None,
                Some(icon_button(Symbols::close, move || {
                    let _ = clear
                        .commands
                        .send(Command::ClearMediaUris { uris: uris.clone() });
                })),
                None,
                None,
                Default::default(),
            ));
        }
    }
    if store.media_cache_loading.get() && media.is_empty() {
        items.push(loading());
    }
    if media.is_empty() && !store.media_cache_loading.get() {
        items.push(crate::components::core::empty_state(
            Icon(Symbols::folder_open).size(Sp(48.0)),
            l10n::text("no_media_found"),
            None,
            None,
        ));
    }
    let clear = store.clone();
    page(
        toolbar(&store, l10n::text("media_cache"), vec![]),
        scrolling("media:cache", super::layout::rows(items)),
        Some(
            Box(Modifier::new().fill_max_width().padding(Dp(12.0))).child(button(
                l10n::text("media_cache_clear_all"),
                true,
                move || {
                    let _ = clear
                        .commands
                        .send(Command::ClearMediaCache { room_id: None });
                },
            )),
        ),
    )
}
