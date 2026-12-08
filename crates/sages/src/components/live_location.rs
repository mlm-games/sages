use std::rc::Rc;

use repose_core::{FontWeight, PaddingValues, prelude::*};
use repose_material::Icon;
use repose_material::material3::*;
use repose_ui::*;

use crate::store::Store;
use crate::{l10n, theme};

pub fn live_location_sheet(store: Rc<Store>, room_id: &str, state: &SheetState) -> View {
    let th = theme();
    let sharing = store.live_sharing_rooms.get().iter().any(|room| room == room_id);
    let busy = store.live_location_busy.get();
    let error = store.live_sharing_error.get();
    let on_web = cfg!(target_arch = "wasm32");
    let on_desktop = cfg!(not(target_os = "android")) && !on_web;
    let description = if on_web {
        "live_location_web_foreground_desc"
    } else if on_desktop {
        "live_location_desktop_desc"
    } else if sharing {
        "live_location_active_desc"
    } else {
        "live_location_inactive_desc"
    };

    let mut column_children: Vec<View> = vec![
        Icon(if sharing {
            crate::symbols::Symbols::location_on
        } else {
            crate::symbols::Symbols::location_searching
        })
        .size(Sp(56.0))
        .color(if sharing { th.primary } else { th.on_surface_variant }),
        Box(Modifier::new().height(theme::spacing::LG)),
        Text(l10n::text(if sharing {
            "live_location_title_sharing"
        } else {
            "live_location_title_share"
        }))
        .size(th.typography.title_large)
        .font_weight(FontWeight::BOLD),
        Box(Modifier::new().height(theme::spacing::SM)),
        Text(l10n::text(description))
            .size(th.typography.body_medium)
            .color(th.on_surface_variant)
            .text_align(repose_core::TextAlign::Center),
    ];
    if let Some(error) = error {
        column_children.push(Box(Modifier::new().height(theme::spacing::SM)));
        column_children.push(
            Text(error)
                .size(th.typography.body_small)
                .color(th.error)
                .text_align(repose_core::TextAlign::Center),
        );
    }
    if on_web && !rlobkit_location::location_source().is_foreground() {
        column_children.push(Box(Modifier::new().height(theme::spacing::SM)));
        column_children.push(
            Text(l10n::text("live_location_web_foreground_desc"))
                .size(th.typography.body_small)
                .color(th.error)
                .text_align(repose_core::TextAlign::Center),
        );
    }
    column_children.push(Box(Modifier::new().height(theme::spacing::XL)));

    if sharing {
        let stop_store = store.clone();
        let stop_room = room_id.to_string();
        column_children.push(
            Button(
                Modifier::new().fill_max_width(),
                move || {
                    if !stop_store.live_location_busy.get() {
                        stop_store.stop_live_location(stop_room.clone());
                        stop_store.live_location_sheet_open.set(false);
                    }
                },
                ButtonConfig {
                    enabled: !busy,
                    colors: Some(ButtonColors {
                        container_color: th.error,
                        content_color: th.on_error,
                        disabled_container_color: th.error,
                        disabled_content_color: th.on_error,
                    }),
                    ..Default::default()
                },
                || {
                    if busy {
                        CircularProgressIndicator(
                            None,
                            CircularProgressIndicatorConfig {
                                modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                                stroke_width: Dp(2.0),
                                color: th.on_error,
                                ..Default::default()
                            },
                        )
                        
                    } else {
                        Row(Modifier::new().align_items(AlignItems::CENTER).gap(theme::spacing::SM))
                            .child((
                                Icon(crate::symbols::Symbols::stop).size(Sp(24.0)),
                                Text(l10n::text("live_location_stop_sharing")),
                            ))
                            
                    }
                },
            ),
        );
    } else {
        let selected = remember_with_key("live-location-duration", || signal(15_u32));
        column_children.push(
            Text(l10n::text("live_location_share_for"))
                .size(th.typography.label_large)
                .font_weight(FontWeight::MEDIUM),
        );
        column_children.push(Box(Modifier::new().height(theme::spacing::MD)));
        let mut chips = Vec::new();
        for (minutes, key) in [
            (15_u32, "live_location_duration_15m"),
            (60_u32, "live_location_duration_1h"),
            (480_u32, "live_location_duration_8h"),
        ] {
            let selected_sig = selected.clone();
            chips.push(
                Box(Modifier::new().weight(1.0)).child(FilterChip(
                    selected.get() == minutes,
                    move || selected_sig.set(minutes),
                    Text(l10n::text(key)),
                    None,
                    None,
                    ChipConfig::default(),
                )),
            );
        }
        column_children.push(
            Row(Modifier::new().fill_max_width().gap(theme::spacing::SM)).with_children(chips),
        );
        column_children.push(Box(Modifier::new().height(theme::spacing::XL)));
        let start_store = store.clone();
        let start_room = room_id.to_string();
        column_children.push(
            Button(
                Modifier::new().fill_max_width(),
                move || {
                    if !start_store.live_location_busy.get() {
                        start_store.share_live_location(start_room.clone(), selected.get());
                    }
                },
                ButtonConfig {
                    enabled: !busy,
                    ..Default::default()
                },
                || {
                    if busy {
                        Row(Modifier::new().align_items(AlignItems::CENTER).gap(theme::spacing::SM))
                            .child((
                                CircularProgressIndicator(
                                    None,
                                    CircularProgressIndicatorConfig {
                                        modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                                        stroke_width: Dp(2.0),
                                        color: th.on_primary,
                                        ..Default::default()
                                    },
                                ),
                                Text(l10n::text("live_location_starting")),
                            ))
                            
                    } else {
                        Row(Modifier::new().align_items(AlignItems::CENTER).gap(theme::spacing::SM))
                            .child((
                                Icon(crate::symbols::Symbols::share).size(Sp(24.0)),
                                Text(l10n::text("live_location_start_sharing")),
                            ))
                            
                    }
                },
            ),
        );
        column_children.push(Box(Modifier::new().height(theme::spacing::MD)));
        column_children.push(
            Text(l10n::text("live_location_shared_with_members"))
                .size(th.typography.body_small)
                .color(th.on_surface_variant)
                .text_align(repose_core::TextAlign::Center),
        );
    }

    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::LG,
                bottom: theme::spacing::XXL,
            })
            .align_items(AlignItems::CENTER),
    )
    .with_children(column_children);
    crate::components::sheets::scroll_sheet_content(state, content)
}

