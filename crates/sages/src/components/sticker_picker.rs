use std::{cell::Cell, rc::Rc};

use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    CircularProgressIndicator, ModalBottomSheet, OutlinedTextField, OutlinedTextFieldConfig,
    SheetState, TextButton,
};
use repose_ui::*;
use sages_core::{ImagePackImageEntry, ImagePackSummary};

use crate::l10n;
use crate::request::Request;
use crate::store::{Command, Store};
use crate::symbols::Symbols;

fn sticker_pack(pack: &ImagePackSummary) -> bool {
    !pack.images.is_empty()
        && (pack.usage.is_empty() || pack.usage.iter().any(|usage| usage == "sticker"))
}

pub fn sticker_picker(
    store: Rc<Store>,
    state: Rc<SheetState>,
    room_id: String,
    thread_root_event_id: Option<String>,
) -> View {
    let sheet_key = state.key(&room_id);
    let query = remember_with_key(format!("{sheet_key}:query"), || signal(String::new()));
    if !state.is_visible() {
        if !query.get().is_empty() {
            query.set(String::new());
        }
        return ModalBottomSheet(
            state,
            Modifier::new(),
            Box(Modifier::new()),
            Default::default(),
        );
    }
    let key = sheet_key;
    let local = remember_with_key(
        format!("{key}:local"),
        Request::<Vec<ImagePackSummary>>::new,
    );
    let discover = remember_with_key(
        format!("{key}:discover"),
        Request::<Vec<ImagePackSummary>>::new,
    );
    let updating = remember_with_key(format!("{key}:update"), Request::<()>::new);
    let initialized = remember_with_key(format!("{key}:initialized"), || Cell::new(false));
    let showing_discovery = remember_with_key(format!("{key}:mode"), || signal(false));
    let update_error = remember_with_key(format!("{key}:error"), || signal(None::<String>));
    let in_discovery = showing_discovery.get();

    if !initialized.replace(true) {
        let room = room_id.clone();
        local.start(&store, move |core| async move {
            core.list_image_packs(room).await
        });
    }
    if let Some(result) = updating.take() {
        match result {
            Ok(_) => {
                let room = room_id.clone();
                local.start(&store, move |core| async move {
                    core.list_image_packs(room).await
                });
                if in_discovery {
                    discover.start(&store, move |core| async move {
                        core.list_all_image_packs(false).await
                    });
                }
            }
            Err(message) => update_error.set(Some(message)),
        }
    }

    let room_packs = local.value();
    let active_packs = if in_discovery {
        discover.value()
    } else {
        room_packs.clone()
    };
    let visible_ids = room_packs.as_ref().and_then(|packs| packs.as_ref().ok());
    let has_any_image = visible_ids.is_some_and(|packs| packs.iter().any(sticker_pack));
    let needle = query.get().trim().to_lowercase();
    let th = theme();

    let toggle = {
        let store = store.clone();
        let mode = showing_discovery.clone();
        let discover = discover.clone();
        move || {
            let open = !mode.get();
            mode.set(open);
            if open && discover.value().is_none() && !discover.pending() {
                discover.start(&store, move |core| async move {
                    core.list_all_image_packs(false).await
                });
            }
        }
    };
    let mut actions = vec![TextButton(
        Modifier::new(),
        toggle,
        Default::default(),
        move || {
            Row(Modifier::new().gap(Dp(6.0)).align_items(AlignItems::CENTER)).child((
                Icon(if in_discovery {
                    Symbols::arrow_back
                } else {
                    Symbols::search
                })
                .size(Sp(18.0)),
                Text(l10n::text(if in_discovery {
                    "sticker_picker_discover_back"
                } else {
                    "sticker_picker_discover"
                })),
            ))
        },
    )];
    if in_discovery {
        let store = store.clone();
        actions.push(crate::components::core::icon_button(
            Symbols::refresh,
            move || {
                if !discover.pending() {
                    discover.start(&store, move |core| async move {
                        core.list_all_image_packs(true).await
                    });
                }
            },
        ));
    }

    let mut pack_views = Vec::new();
    match active_packs {
        None => pack_views.push(
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(172.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(CircularProgressIndicator(None, Default::default())),
        ),
        Some(Err(message)) => pack_views.push(Text(message).color(th.error)),
        Some(Ok(packs)) => {
            if store
                .rooms
                .get()
                .iter()
                .any(|room| room.room_id == room_id && room.is_encrypted)
            {
                pack_views.push(
                    Text(l10n::text("sticker_pack_unencrypted_notice"))
                        .size(th.typography.body_small)
                        .color(th.on_surface_variant),
                );
            }
            let mut found = false;
            let any_sticker_pack = packs.iter().any(sticker_pack);
            for pack in packs.iter().filter(|pack| sticker_pack(pack)) {
                let filtered_images: Vec<&ImagePackImageEntry> = pack
                    .images
                    .iter()
                    .filter(|image| {
                        needle.is_empty()
                            || image.shortcode.to_lowercase().contains(&needle)
                            || image
                                .body
                                .as_deref()
                                .is_some_and(|body| body.to_lowercase().contains(&needle))
                    })
                    .collect();
                if filtered_images.is_empty() {
                    continue;
                }
                if in_discovery
                    && visible_ids.is_some_and(|visible| {
                        visible.iter().any(|entry| entry.pack_id == pack.pack_id)
                    })
                {
                    continue;
                }
                found = true;
                let (source, key, enabled) = (
                    pack.source_room.clone(),
                    pack.state_key.clone(),
                    pack.is_global,
                );
                let enable = {
                    let store = store.clone();
                    let updating = updating.clone();
                    move || {
                        if !updating.pending() {
                            let (source, key) = (source.clone(), key.clone());
                            updating.start(&store, move |core| async move {
                                core.set_image_pack_enabled(source, key, !enabled).await
                            });
                        }
                    }
                };
                let title = pack
                    .display_name
                    .clone()
                    .or_else(|| pack.source_room_name.clone())
                    .unwrap_or_else(|| l10n::text("picker_sticker_pack"));
                pack_views.push(
                    Row(Modifier::new()
                        .fill_max_width()
                        .align_items(AlignItems::CENTER))
                    .child((
                        Text(title)
                            .size(th.typography.title_medium)
                            .modifier(Modifier::new().weight(1.0)),
                        TextButton(Modifier::new(), enable, Default::default(), move || {
                            Text(l10n::text(if enabled {
                                "sticker_pack_disable_globally"
                            } else {
                                "sticker_pack_enable_globally"
                            }))
                        }),
                    )),
                );
                let tiles = filtered_images
                    .iter()
                    .map(|&image| {
                        sticker_tile(&store, &room_id, thread_root_event_id.as_deref(), image)
                    })
                    .collect();
                pack_views.push(
                    FlowRow(
                        Modifier::new().fill_max_width().gap(Dp(6.0)),
                        Default::default(),
                    )
                    .with_children(tiles),
                );
            }
            if !found {
                pack_views.push(
                    Box(Modifier::new()
                        .fill_max_width()
                        .height(Dp(172.0))
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER))
                    .child(Text(l10n::text(if !any_sticker_pack {
                        if in_discovery {
                            "sticker_picker_discover_none"
                        } else {
                            "picker_no_sticker_packs"
                        }
                    } else if !needle.is_empty() {
                        "search_no_results"
                    } else if in_discovery {
                        "sticker_picker_discover_none"
                    } else {
                        "picker_no_sticker_packs"
                    }))),
                );
            }
        }
    }
    if let Some(error) = update_error.get() {
        pack_views.push(Text(error).color(th.error));
    }

    let packs = repose_ui::scroll::ScrollArea(
        Modifier::new().fill_max_width().max_height(Dp(360.0)),
        repose_ui::scroll::remember_scroll_state(format!("{}:packs:{needle}", state.key("packs"))),
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .gap(Dp(8.0)),
        )
        .with_children(pack_views),
    );
    let mut content_children = vec![Row(Modifier::new()
        .fill_max_width()
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::SPACE_BETWEEN))
    .with_children(actions)];
    if !in_discovery && has_any_image {
        let query_field = query.clone();
        content_children.push(
            OutlinedTextField(
                Modifier::new().fill_max_width().margin_horizontal(Dp(16.0)),
                query.get(),
                move |value| query_field.set(value),
                OutlinedTextFieldConfig {
                    placeholder: Some(l10n::text("picker_search_images")),
                    shape_radius: Some(Dp(16.0)),
                    ..Default::default()
                },
            ),
        );
    }
    content_children.push(packs);
    let content = Column(Modifier::new().fill_max_width()).with_children(content_children);
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

fn sticker_tile(
    store: &Rc<Store>,
    room_id: &str,
    thread_root: Option<&str>,
    image: &ImagePackImageEntry,
) -> View {
    let source = image.thumbnail_mxc_uri.as_deref().unwrap_or(&image.mxc_url);
    let handle = store.image_handle(&format!("{source}@128"));
    if handle.is_none() {
        store.request_image(source, 128);
    }
    let (store, image, room_id, thread_root) = (
        store.clone(),
        image.clone(),
        room_id.to_owned(),
        thread_root.map(str::to_owned),
    );
    Box(Modifier::new()
        .size(Dp(64.0), Dp(64.0))
        .clip_rounded(Dp(8.0))
        .background(theme().surface_container)
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER)
        .on_click(move || {
            let _ = store.commands.send(Command::SendSticker {
                room_id: room_id.clone(),
                mxc_url: image.mxc_url.clone(),
                body: image
                    .body
                    .clone()
                    .unwrap_or_else(|| image.shortcode.clone()),
                info_json: image.info_json.clone(),
                thread_root_event_id: thread_root.clone(),
            });
            store.sticker_picker_open.set(false);
        }))
    .child(match handle {
        Some(handle) => {
            Image(Modifier::new().fill_max_size(), handle).image_fit(repose_core::ImageFit::Contain)
        }
        None => Icon(Symbols::sentiment_satisfied)
            .size(Sp(24.0))
            .color(theme().on_surface_variant),
    })
}
