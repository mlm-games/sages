use repose_material::ripple::{RippleConfig, ripple};
use std::rc::Rc;

use repose_core::Sp;
use repose_core::prelude::*;
use repose_material::material3::{Surface, SurfaceConfig};
use repose_ui::*;

use mages_core::ReactionSummary;

use crate::components::avatar::avatar;
use crate::store::{Command, Store};

const REACTION_PX: u32 = 48;
const REACTION_DP: f32 = 20.0;

fn reaction_key_view(store: Rc<Store>, key: &str) -> View {
    if key.starts_with("mxc://") {
        let cache_key = format!("{key}@{REACTION_PX}");
        if let Some(handle) = store.image_handle(&cache_key) {
            return Image(
                Modifier::new().size(Dp(REACTION_DP), Dp(REACTION_DP)),
                handle,
            )
            .image_fit(repose_core::ImageFit::Contain);
        }
        store.request_image(key, REACTION_PX);
        return Box(Modifier::new()
            .size(Dp(REACTION_DP), Dp(REACTION_DP))
            .clip_rounded(Dp(4.0))
            .background(theme().surface_variant));
    }
    Text(key).size(Sp(20.0)).single_line()
}

pub fn reaction_chips_row(
    store: Rc<Store>,
    room_id: &str,
    event_id: &str,
    chips: Vec<ReactionSummary>,
    show_avatars: bool,
) -> Option<View> {
    if chips.is_empty() {
        return None;
    }
    let rows: Vec<View> = chips
        .into_iter()
        .map(|chip| reaction_chip(store.clone(), room_id, event_id, chip, show_avatars))
        .collect();
    Some(FlowRow(Modifier::new().padding(Dp(2.0)), Default::default()).with_children(rows))
}

fn reaction_chip(
    store: Rc<Store>,
    room_id: &str,
    event_id: &str,
    chip: ReactionSummary,
    show_avatars: bool,
) -> View {
    let th = theme();
    let is_selected = chip.mine;
    let background = if is_selected {
        th.primary_container
    } else {
        th.surface_container
    };
    let outline = if is_selected {
        th.surface_container_low
    } else {
        th.surface_container_lowest
    };

    let room_id = room_id.to_string();
    let event_id = event_id.to_string();
    let key = chip.key.clone();

    let emoji = reaction_key_view(store.clone(), &chip.key);

    let mut children: Vec<View> = vec![emoji];
    if show_avatars && !chip.user_ids.is_empty() {
        let mut avatar_row: Vec<View> = Vec::new();
        for (index, user_id) in chip.user_ids.iter().take(3).enumerate() {
            let mut avatar_modifier = Modifier::new();
            if index > 0 {
                avatar_modifier = avatar_modifier.offset_left(Dp(-6.0));
            }
            avatar_row.push(
                Box(avatar_modifier).child(avatar(
                    &store,
                    user_id,
                    None,
                    Dp(20.0),
                    th.surface_container_high,
                    th.on_surface,
                )),
            );
        }
        let hidden = chip.count.saturating_sub(avatar_row.len() as u32);
        children.push(
            Row(Modifier::new().align_items(AlignItems::CENTER))
                .with_children(avatar_row),
        );
        if hidden > 0 {
            children.push(
                Text(format!("+{hidden}"))
                    .size(Sp(12.0))
                    .color(th.on_surface_variant),
            );
        } else {
            children.push(Text(chip.count.to_string()).size(Sp(13.0)));
        }
    } else {
        children.push(Text(chip.count.to_string()).size(Sp(13.0)));
    }

    Surface(
        SurfaceConfig {
            color: background,
            shape_radius: Dp(999.0),
            tonal_elevation: Dp(0.0),
            shadow_elevation: Dp(0.0),
            border: Some((Dp(1.0), outline)),
            modifier: Modifier::new()
                .margin_horizontal(Dp(-2.0))
                .indication(ripple(RippleConfig {
                    color: Some(th.on_surface),
                    ..Default::default()
                }))
                .clickable()
                .on_click(move || {
                let _ = store.commands.send(Command::React {
                    room_id: room_id.clone(),
                    event_id: event_id.clone(),
                    key: key.clone(),
                });
            }),
            ..Default::default()
        },
        || {
            Row(Modifier::new()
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
