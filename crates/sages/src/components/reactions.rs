use std::rc::Rc;

use repose_core::Sp;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    OutlinedTextField, OutlinedTextFieldConfig, Surface, SurfaceConfig,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use sages_core::{ImagePackSummary, MessageEvent, ReactionSummary};

use crate::components::core::{empty_state, pad_hv, ripple_clickable, secondary_click};
use crate::components::sticker_picker::{pack_grid, pack_image_tile};
use crate::l10n;
use crate::settings::MediaPreviewsMode;
use crate::store::Store;
use crate::symbols::Symbols;

const REACTION_PX: u32 = 64;

pub fn image_picker(
    store: &Store,
    key: &str,
    packs: &[ImagePackSummary],
    encrypted: bool,
    choose: Rc<dyn Fn(String)>,
) -> View {
    let th = theme();
    let query = remember_with_key(format!("{key}:query"), || signal(String::new()));
    let text = query.get();
    let needle = text.trim().to_lowercase();
    let has_images = packs.iter().any(|pack| !pack.images.is_empty());
    let mut content = Vec::new();
    if has_images {
        content.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(8.0))))
            .child(OutlinedTextField(
                Modifier::new().fill_max_width(),
                text,
                move |value| query.set(value),
                OutlinedTextFieldConfig {
                    placeholder: Some(l10n::text("picker_search_images")),
                    leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
                    single_line: true,
                    ..Default::default()
                },
            )),
        );
    }
    let mut sections = Vec::new();
    for pack in packs {
        let id = format!("{key}:{}", pack.pack_id);
        let tiles: Vec<_> = pack
            .images
            .iter()
            .filter(|image| {
                needle.is_empty()
                    || image.shortcode.to_lowercase().contains(&needle)
                    || image
                        .body
                        .as_ref()
                        .is_some_and(|body| body.to_lowercase().contains(&needle))
            })
            .map(|image| {
                let url = image.mxc_url.clone();
                let choose = choose.clone();
                pack_image_tile(
                    store,
                    &format!("{id}:{}", image.shortcode),
                    image,
                    Dp(64.0),
                    move || choose(url.clone()),
                )
            })
            .collect();
        if tiles.is_empty() {
            continue;
        }
        sections.push(
            Text(
                pack.display_name
                    .as_ref()
                    .unwrap_or(&pack.source_room)
                    .clone(),
            )
            .type_style(th.typography.label_medium)
            .single_line()
            .overflow_ellipsize()
            .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                top: Dp(8.0),
                ..Default::default()
            })),
        );
        sections.push(Column(pack_grid(&id)).with_children(tiles));
    }
    if sections.is_empty() {
        let (icon, title, subtitle) = if has_images {
            (
                Symbols::search,
                "search_no_results_found",
                Some(l10n::text("try_different_search")),
            )
        } else {
            (Symbols::add_reaction, "picker_no_reaction_images", None)
        };
        content.push(
            Box(Modifier::new().fill_max_width().height(Dp(200.0))).child(empty_state(
                Icon(icon)
                    .size(Sp(64.0))
                    .color(th.on_surface_variant.with_alpha_f32(0.6)),
                l10n::text(title),
                subtitle,
                None,
            )),
        );
    } else {
        if encrypted {
            sections.insert(
                0,
                Text(l10n::text("sticker_pack_unencrypted_notice"))
                    .type_style(th.typography.body_small)
                    .color(th.on_surface_variant)
                    .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                        bottom: Dp(8.0),
                        ..Default::default()
                    })),
            );
        }
        content.push(ScrollArea(
            Modifier::new().fill_max_width().max_height(Dp(400.0)),
            remember_scroll_state(format!("{key}:grid")),
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(repose_core::PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp(8.0),
                        bottom: Dp(24.0),
                    })
                    .gap(Dp(8.0)),
            )
            .with_children(sections),
        ));
    }
    Column(Modifier::new().fill_max_width()).with_children(content)
}

pub(crate) fn reaction_key_view(store: &Store, room: &str, key: &str) -> View {
    let font_size = store.settings.get().font_size as f32;
    let line_height = Sp(font_size * 1.25);
    let label_dp = line_height.to_px().to_dp().0;
    if key.starts_with("mxc://") {
        let allowed = match store.settings.get().media_previews {
            MediaPreviewsMode::On => true,
            MediaPreviewsMode::Private => store
                .room_profile_for(room)
                .is_some_and(|profile| profile.is_dm),
            MediaPreviewsMode::Off => false,
        };
        let cache_key = Store::file_image_key(key, REACTION_PX);
        let mut tile = Modifier::new().size(Dp(label_dp), Dp(label_dp));
        if let Some(label) = store.reaction_shortcode(room, key) {
            tile = tile.semantics(Semantics::new(Role::Image).with_label(label));
        }
        if allowed {
            if let Some(handle) = store.image_handle(&cache_key) {
                return Image(tile, handle).image_fit(repose_core::ImageFit::Contain);
            }
            store.request_image_file(key, REACTION_PX);
        }
        return Box(tile
            .clip_rounded(Dp(4.0))
            .background(theme().on_surface_variant.with_alpha_f32(0.15)));
    }
    Box(Modifier::new().max_width(Dp(label_dp * 6.0))).child(
        Text(key)
            .size(Sp(font_size))
            .line_height(line_height)
            .single_line()
            .overflow_ellipsize(),
    )
}

pub(crate) fn avatar_url_for_user(store: &Store, user_id: &str) -> Option<String> {
    store
        .messages
        .get()
        .iter()
        .chain(store.thread_messages.get().iter())
        .find(|m| m.sender == user_id)
        .and_then(|m| m.sender_avatar_url.clone())
}

pub fn reaction_chips_row(
    store: Rc<Store>,
    event: &MessageEvent,
    show_avatars: bool,
    max_visible: Option<usize>,
    on_react: Rc<dyn Fn(String)>,
) -> Option<View> {
    let chips = &event.reactions;
    if chips.is_empty() {
        return None;
    }
    let mut rows: Vec<View> = chips
        .iter()
        .take(max_visible.unwrap_or(chips.len()))
        .map(|chip| reaction_chip(&store, &event.room_id, chip, show_avatars, on_react.clone()))
        .collect();
    let hidden = chips.len() - rows.len();
    if hidden > 0 {
        let th = theme();
        rows.push(Surface(
            SurfaceConfig {
                color: th.surface_container,
                shape_radius: Dp(999.0),
                border: Some((Dp(1.0), th.surface_container_lowest)),
                modifier: Modifier::new().margin_horizontal(Dp(-1.0)),
                ..Default::default()
            },
            || {
                Text(format!("+{hidden}"))
                    .type_style(th.typography.label_small)
                    .size(Sp(13.0))
                    .color(th.on_surface_variant)
                    .modifier(
                        Modifier::new().padding_values(super::core::pad_hv(Dp(10.0), Dp(6.0))),
                    )
            },
        ));
    }
    Some(
        FlowRow(
            Modifier::new()
                .padding_values(repose_core::PaddingValues {
                    left: Dp(2.0),
                    ..Default::default()
                })
                .row_gap(Dp(2.0)),
            Default::default(),
        )
        .with_children(rows),
    )
}

fn reaction_chip(
    store: &Store,
    room_id: &str,
    chip: &ReactionSummary,
    show_avatars: bool,
    on_react: Rc<dyn Fn(String)>,
) -> View {
    let th = theme();
    let is_selected = chip.mine;
    let background = if is_selected {
        th.primary_container
    } else {
        th.surface_container
    };
    let content_color = if is_selected {
        th.on_primary_container
    } else {
        th.on_surface
    };
    let outline = if is_selected {
        th.surface_container_low
    } else {
        th.surface_container_lowest
    };

    let key = chip.key.clone();

    let emoji = with_content_color(content_color, || {
        reaction_key_view(store, room_id, &chip.key)
    });

    let mut children: Vec<View> = vec![emoji];
    if show_avatars && !chip.user_ids.is_empty() {
        let mut avatar_row: Vec<View> = Vec::new();
        for (index, user_id) in chip.user_ids.iter().take(3).enumerate() {
            let mut avatar_modifier = Modifier::new();
            if index > 0 {
                avatar_modifier.margin_left = Some(Dp(-6.0));
            }
            avatar_row.push(
                Box(avatar_modifier).child(crate::components::avatar::palette_avatar(
                    store,
                    user_id,
                    avatar_url_for_user(store, user_id).as_deref(),
                    Dp(20.0),
                    user_id,
                )),
            );
        }
        let hidden = chip.count.saturating_sub(avatar_row.len() as u32);
        children
            .push(Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(avatar_row));
        if hidden > 0 {
            children.push(
                Box(Modifier::new().padding_values(repose_core::PaddingValues {
                    left: Dp(2.0),
                    ..Default::default()
                }))
                .child(
                    Text(format!("+{hidden}"))
                        .type_style(th.typography.label_small)
                        .size(Sp(12.0))
                        .color(th.on_surface_variant),
                ),
            );
        }
    } else {
        children.push(
            Text(chip.count.to_string())
                .type_style(th.typography.label_small)
                .size(Sp(13.0))
                .color(content_color),
        );
    }

    let modifier = secondary_click(
        ripple_clickable(content_color)
            .on_long_click(|| {})
            .on_click(move || on_react(key.clone())),
        Rc::new(|| {}),
    );
    Surface(
        SurfaceConfig {
            color: background,
            content_color: Some(content_color),
            shape_radius: Dp(999.0),
            tonal_elevation: Dp(0.0),
            shadow_elevation: Dp(0.0),
            border: Some((Dp(1.0), outline)),
            modifier: Modifier::new().margin_horizontal(Dp(-1.0)),
            ..Default::default()
        },
        || {
            Row(modifier
                .padding_values(repose_core::PaddingValues {
                    top: Dp(6.0),
                    bottom: Dp(6.0),
                    left: Dp(10.0),
                    right: Dp(10.0),
                })
                .gap(Dp(6.0))
                .align_items(AlignItems::CENTER))
            .with_children(children)
        },
    )
}
