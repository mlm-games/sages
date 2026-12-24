use std::{
    cell::Cell,
    hash::{Hash, Hasher},
    rc::Rc,
};
use web_time::Duration;

use repose_core::{PaddingValues, prelude::*};
use repose_material::Icon;
use repose_material::material3::{
    CircularProgressIndicator, IconButton, IconButtonConfig, ModalBottomSheet, OutlinedTextField,
    OutlinedTextFieldConfig, SheetState, TextButton,
};
use repose_ui::*;
use sages_core::{ImagePackImageEntry, ImagePackSummary};

use crate::l10n;
use crate::request::Request;
use crate::store::{Command, Store};
use crate::symbols::Symbols;
use crate::theme;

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
    let discover = remember_with_key(
        format!("{key}:discover"),
        Request::<Vec<ImagePackSummary>>::new,
    );
    let updating = remember_with_key(format!("{key}:update"), Request::<()>::new);
    let showing_discovery = remember_with_key(format!("{key}:mode"), || signal(false));
    let update_error = remember_with_key(format!("{key}:error"), || signal(None::<String>));
    let in_discovery = showing_discovery.get();

    if let Some(result) = updating.take() {
        match result {
            Ok(_) => {
                store.reload_image_packs(&room_id);
                if in_discovery {
                    discover.start(&store, move |core| async move {
                        core.list_all_image_packs(false).await
                    });
                }
            }
            Err(message) => update_error.set(Some(message)),
        }
    }

    let room_packs = store.room_image_packs(&room_id);
    let active_packs = if in_discovery {
        discover.value()
    } else {
        room_packs.clone()
    };
    let visible_ids = room_packs.as_ref().and_then(|packs| packs.as_ref().ok());
    let has_any_image = visible_ids.is_some_and(|packs| packs.iter().any(sticker_pack));
    let needle = if in_discovery {
        String::new()
    } else {
        query.get().trim().to_lowercase()
    };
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
                    Symbols::travel_explore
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
        let discovering = discover.pending();
        actions.push(
            IconButton(
                if discovering {
                    CircularProgressIndicator(
                        None,
                        repose_material::material3::CircularProgressIndicatorConfig {
                            size: Dp(16.0),
                            stroke_width: Dp(2.0),
                            ..Default::default()
                        },
                    )
                } else {
                    Icon(Symbols::refresh).size(Sp(18.0))
                },
                move || {
                    if !discover.pending() {
                        discover.start(&store, move |core| async move {
                            core.list_all_image_packs(true).await
                        });
                    }
                },
                repose_material::material3::IconButtonConfig {
                    enabled: !discovering,
                    container_size: Some(repose_core::DpSize::new(
                        crate::theme::sizes::TOUCH_TARGET,
                        crate::theme::sizes::TOUCH_TARGET,
                    )),
                    ..Default::default()
                },
            )
            .semantics(
                Semantics::new(Role::Button)
                    .with_label(l10n::text("sticker_picker_discover_refresh")),
            ),
        );
    }

    let mut pack_views = Vec::new();
    match active_packs {
        None => pack_views.push(
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(200.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(CircularProgressIndicator(None, Default::default())),
        ),
        Some(Err(message)) => pack_views.push(Text(message).color(th.error)),
        Some(Ok(packs)) => {
            let encrypted = store
                .rooms
                .get()
                .iter()
                .any(|room| room.room_id == room_id && room.is_encrypted);
            let mut sections = Vec::new();
            let any_sticker_pack = packs.iter().any(sticker_pack);
            for (index, pack) in packs
                .iter()
                .enumerate()
                .filter(|(_, pack)| sticker_pack(pack))
            {
                let filtered_images = matching_images(pack, &needle);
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
                let (source, state_key, enabled) = (
                    pack.source_room.clone(),
                    pack.state_key.clone(),
                    pack.is_global,
                );
                let enable = {
                    let store = store.clone();
                    let updating = updating.clone();
                    move || {
                        if !updating.pending() {
                            let (source, key) = (source.clone(), state_key.clone());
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
                    .unwrap_or_else(|| pack.source_room.clone());
                let updating_pack = updating.pending();
                let heading = Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        top: theme::spacing::SM,
                        ..Default::default()
                    })
                    .gap(theme::spacing::SM)
                    .align_items(AlignItems::CENTER))
                .child((
                    Column(Modifier::new().weight(1.0)).child({
                        let mut lines = vec![
                            Text(title.clone())
                                .type_style(th.typography.label_medium)
                                .max_lines(1)
                                .overflow_ellipsize(),
                        ];
                        if in_discovery && pack.display_name.is_some() {
                            lines.push(
                                Text(
                                    pack.source_room_name
                                        .clone()
                                        .unwrap_or_else(|| pack.source_room.clone()),
                                )
                                .type_style(th.typography.label_small)
                                .color(th.on_surface_variant)
                                .max_lines(1)
                                .overflow_ellipsize(),
                            );
                        }
                        lines
                    }),
                    if let Some(attribution) = &pack.attribution {
                        Text(attribution.clone())
                            .type_style(th.typography.label_small)
                            .color(th.on_surface_variant)
                            .max_lines(1)
                            .overflow_ellipsize()
                            .modifier(Modifier::new().weight_with_fill(1.0, false))
                    } else {
                        Box(Modifier::new())
                    },
                    IconButton(
                        if updating_pack {
                            CircularProgressIndicator(
                                None,
                                repose_material::material3::CircularProgressIndicatorConfig {
                                    size: Dp(16.0),
                                    stroke_width: Dp(2.0),
                                    ..Default::default()
                                },
                            )
                        } else {
                            Icon(Symbols::public).size(Sp(18.0)).color(if enabled {
                                th.primary
                            } else {
                                th.on_surface_variant
                            })
                        },
                        enable,
                        repose_material::material3::IconButtonConfig {
                            enabled: !updating_pack,
                            container_size: Some(repose_core::DpSize::new(
                                crate::theme::sizes::TOUCH_TARGET,
                                crate::theme::sizes::TOUCH_TARGET,
                            )),
                            ..Default::default()
                        },
                    )
                    .semantics(Semantics::new(Role::Button).with_label(
                        l10n::text(if enabled {
                            "sticker_pack_disable_globally"
                        } else {
                            "sticker_pack_enable_globally"
                        }),
                    )),
                ));
                sections.push(PackSection {
                    index,
                    heading,
                    images: filtered_images,
                });
            }
            if !sections.is_empty() {
                let sender = store.clone();
                pack_views.push(pack_grid(
                    store.clone(),
                    format!("{key}:grid:{in_discovery}:{needle}"),
                    packs,
                    sections,
                    encrypted,
                    Dp(56.0),
                    Rc::new(move |image| {
                        let _ = sender.commands.send(Command::SendSticker {
                            room_id: room_id.clone(),
                            mxc_url: image.mxc_url.clone(),
                            body: image
                                .body
                                .clone()
                                .unwrap_or_else(|| image.shortcode.clone()),
                            info_json: image.info_json.clone(),
                            thread_root_event_id: thread_root_event_id.clone(),
                        });
                        sender.sticker_picker_open.set(false);
                    }),
                ));
            } else {
                if any_sticker_pack && !needle.is_empty() {
                    pack_views.push(
                        Box(Modifier::new()
                            .fill_max_width()
                            .height(Dp(200.0))
                            .align_items(AlignItems::CENTER)
                            .justify_content(JustifyContent::CENTER))
                        .child(
                            Text(l10n::text("search_no_results"))
                                .type_style(th.typography.body_medium)
                                .color(th.on_surface_variant),
                        ),
                    );
                } else if in_discovery {
                    pack_views.push(
                        Box(Modifier::new().fill_max_width().height(Dp(200.0))).child(
                            crate::components::core::empty_state(
                                Icon(Symbols::travel_explore)
                                    .size(Sp(64.0))
                                    .color(th.on_surface_variant.with_alpha_f32(0.6)),
                                l10n::text("sticker_picker_discover_none"),
                                None,
                                None,
                            ),
                        ),
                    );
                } else {
                    pack_views.push(
                        Box(Modifier::new().fill_max_width().height(Dp(200.0))).child(
                            crate::components::core::empty_state(
                                Icon(Symbols::collections_bookmark)
                                    .size(Sp(64.0))
                                    .color(th.on_surface_variant.with_alpha_f32(0.6)),
                                l10n::text("picker_no_sticker_packs"),
                                None,
                                None,
                            ),
                        ),
                    );
                }
            }
        }
    }
    if let Some(error) = update_error.get() {
        pack_views.push(Text(error).color(th.error));
    }

    let mut content_children = vec![
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(super::core::pad_hv(theme::spacing::SM, Dp::ZERO))
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .with_children(actions),
    ];
    if !in_discovery && has_any_image {
        let query_field = query.clone();
        content_children.push(OutlinedTextField(
            Modifier::new()
                .fill_max_width()
                .padding_values(crate::components::core::pad_hv(
                    theme::spacing::LG,
                    theme::spacing::SM,
                )),
            query.get(),
            move |value| query_field.set(value),
            OutlinedTextFieldConfig {
                placeholder: Some(l10n::text("picker_search_images")),
                leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
                single_line: true,
                ..Default::default()
            },
        ));
    }
    content_children.extend(pack_views);
    let content = Column(Modifier::new().fill_max_width()).with_children(content_children);
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

pub(super) fn matching_images(pack: &ImagePackSummary, needle: &str) -> Vec<usize> {
    pack.images
        .iter()
        .enumerate()
        .filter_map(|(i, image)| {
            (needle.is_empty()
                || image.shortcode.to_lowercase().contains(needle)
                || image
                    .body
                    .as_ref()
                    .is_some_and(|body| body.to_lowercase().contains(needle)))
            .then_some(i)
        })
        .collect()
}

pub(super) struct PackSection {
    pub index: usize,
    pub heading: View,
    pub images: Vec<usize>,
}

#[derive(Clone)]
enum PackRow {
    Heading(View),
    Images(usize, Vec<usize>),
}

pub(super) fn pack_grid(
    store: Rc<Store>,
    key: String,
    packs: Rc<Vec<ImagePackSummary>>,
    sections: Vec<PackSection>,
    encrypted: bool,
    cell: Dp,
    choose: Rc<dyn Fn(&ImagePackImageEntry)>,
) -> View {
    let columns = remember_with_key(format!("{key}:columns"), || signal(1usize));
    let count = columns.get();
    let state = remember_with_key(format!("{key}:rows"), LazyColumnState::new);
    let mut rows = Vec::new();
    let spacing = theme::spacing::SM;
    let padding = PaddingValues {
        left: theme::spacing::LG,
        right: theme::spacing::LG,
        top: spacing,
        bottom: theme::spacing::XL,
    };
    let mut height = padding.top.0 + padding.bottom.0;
    if encrypted {
        height += theme().typography.body_small.line_height.to_px().to_dp().0 + spacing.0;
        rows.push((
            String::from("notice"),
            PackRow::Heading(
                Text(l10n::text("sticker_pack_unencrypted_notice"))
                    .type_style(theme().typography.body_small)
                    .color(theme().on_surface_variant)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        bottom: spacing,
                        ..Default::default()
                    })),
            ),
        ));
    }
    for section in sections {
        let pack = &packs[section.index];
        height += if cell == Dp(56.0) {
            theme::sizes::TOUCH_TARGET.0
        } else {
            theme()
                .typography
                .label_medium
                .line_height
                .to_px()
                .to_dp()
                .0
        } + spacing.0;
        rows.push((
            format!("header:{}", pack.pack_id),
            PackRow::Heading(section.heading),
        ));
        for chunk in section.images.chunks(count) {
            height += cell.0;
            rows.push((
                format!(
                    "images:{}:{}",
                    pack.pack_id, pack.images[chunk[0]].shortcode
                ),
                PackRow::Images(section.index, chunk.to_vec()),
            ));
        }
    }
    height += rows.len().saturating_sub(1) as f32 * spacing.0;
    let margin = padding.left.to_px().0.round() + padding.right.to_px().0.round();
    let minimum = Dp(64.0).to_px().0.round().max(1.0);
    let gap = spacing.to_px().0.round();
    LazyColumn(
        rows,
        |(id, _)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut h);
            h.finish()
        },
        move |(_, row), _| match row {
            PackRow::Heading(view) => view,
            PackRow::Images(index, images) => {
                let pack = &packs[index];
                let tiles = images
                    .into_iter()
                    .map(|i| {
                        let image = &pack.images[i];
                        let chosen = image.clone();
                        let choose = choose.clone();
                        pack_image_tile(
                            &store,
                            &format!("{key}:{}:{}", pack.pack_id, image.shortcode),
                            image,
                            cell,
                            move || choose(&chosen),
                        )
                    })
                    .collect();
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .grid(count, spacing, spacing),
                )
                .with_children(tiles)
            }
        },
        LazyColumnConfig {
            state,
            content_padding: padding,
            spacing,
            modifier: Modifier::new()
                .fill_max_width()
                .height(Dp(height.min(400.0)))
                .flex_shrink(1.0)
                .on_size_changed(move |size| {
                    columns.set_neq((((size.x - margin + gap) / (minimum + gap)) as usize).max(1));
                }),
            ..Default::default()
        },
    )
}

pub fn pack_image_tile(
    store: &Store,
    key: &str,
    image: &ImagePackImageEntry,
    cell: Dp,
    click: impl Fn() + 'static,
) -> View {
    let interactions = remember_with_key(
        format!("{key}:interaction"),
        repose_core::MutableInteractionSource::new,
    );
    let mime = image
        .mime
        .as_deref()
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let tgs = matches!(
        mime.as_str(),
        "application/x-tgsticker" | "application/tgs" | "image/tgs"
    ) || image
        .mxc_url
        .split(['?', '#'])
        .next()
        .is_some_and(|s| s.to_ascii_lowercase().ends_with(".tgs"));
    let animated = tgs
        || image.is_animated == Some(true)
        || matches!(mime.as_str(), "image/gif" | "image/webp" | "image/apng");
    let mut handle = None;
    if animated {
        let source = interactions.source();
        let active = source.collect_is_pressed()
            || source.collect_is_hovered()
            || source.collect_is_focused();
        let previous = remember_with_key(format!("{key}:active"), || Cell::new(false));
        let play = remember_with_key(format!("{key}:play"), || signal(false));
        let timer = remember_with_key(format!("{key}:delay"), || {
            repose_core::timer::Debouncer::new(Duration::from_millis(120))
        });
        if previous.replace(active) != active {
            if active {
                let play = play.clone();
                timer.call(move || play.set(true));
            } else {
                timer.cancel_pending();
                play.set_neq(false);
            }
        }
        if play.get() && !store.settings.get().reduce_motion {
            handle = store.animated_image_handle(&Store::file_image_key(&image.mxc_url, 128));
            if handle.is_none() {
                store.request_image_file(&image.mxc_url, 128);
            }
        }
    }
    if handle.is_none() {
        let file = if tgs {
            Some(image.mxc_url.as_str())
        } else {
            image.thumbnail_mxc_uri.as_deref()
        };
        let source = file.unwrap_or(&image.mxc_url);
        let key = if file.is_some() {
            Store::file_image_key(source, 128)
        } else {
            format!("{source}@128")
        };
        handle = store.image_handle(&key);
        if handle.is_none() {
            if file.is_some() {
                store.request_image_file(source, 128);
            } else {
                store.request_image(source, 128);
            }
        }
    }
    Center(Modifier::new().fill_max_width().height(cell)).child(
        Box(Modifier::new()
            .size(cell, cell)
            .clip_rounded(Dp(8.0))
            .background(theme().surface_variant)
            .semantics(
                Semantics::new(Role::Button).with_label(
                    image
                        .body
                        .clone()
                        .unwrap_or_else(|| image.shortcode.clone()),
                ),
            )
            .clickable_with_source(&interactions)
            .on_click(click))
        .child(match handle {
            Some(handle) => Image(Modifier::new().fill_max_size(), handle)
                .image_fit(repose_core::ImageFit::Contain),
            None => Box(Modifier::new()),
        }),
    )
}
