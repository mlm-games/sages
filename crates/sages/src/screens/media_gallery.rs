use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::*;
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::*;
use sages_core::{AttachmentKind, MessageEvent};
use std::rc::Rc;

use super::layout::*;
use crate::{
    components::format,
    l10n,
    store::{Command, Store},
    symbols::Symbols,
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Images,
    Videos,
    Files,
    Links,
}

fn media_kind(e: &MessageEvent) -> Option<AttachmentKind> {
    e.attachment.as_ref().map(|a| a.kind)
}

fn thumb(store: &Store, event: &MessageEvent) -> Option<repose_core::ImageHandle> {
    event
        .attachment
        .as_ref()
        .and_then(|attachment| store.attachment_image(attachment, 320, true))
}

/// The grid a tab renders: adaptive square tiles for media, rows for files.
enum GridBody {
    MonthTiles(Vec<MessageEvent>, AttachmentKind),
    Files,
    Links,
}

fn month_label(timestamp_ms: u64) -> String {
    crate::components::format::local_from_epoch_ms(timestamp_ms as i64)
        .map(|time| time.format("%B %Y").to_string())
        .unwrap_or_default()
}

fn gallery_grid_items(events: Vec<MessageEvent>) -> Vec<GridBody> {
    use std::collections::BTreeMap;

    let mut images: BTreeMap<String, Vec<MessageEvent>> = BTreeMap::new();
    let mut videos: BTreeMap<String, Vec<MessageEvent>> = BTreeMap::new();
    for event in events {
        let Some(kind) = media_kind(&event) else {
            continue;
        };
        let month = month_label(event.timestamp_ms);
        match kind {
            AttachmentKind::Image => images.entry(month).or_default().push(event),
            AttachmentKind::Video | AttachmentKind::Audio => {
                videos.entry(month).or_default().push(event)
            }
            _ => {}
        }
    }
    let mut items = Vec::new();
    for (_, events) in images {
        let mut events = events;
        events.sort_by_key(|event| std::cmp::Reverse(event.timestamp_ms));
        items.push(GridBody::MonthTiles(events, AttachmentKind::Image));
    }
    for (_, events) in videos {
        let mut events = events;
        events.sort_by_key(|event| std::cmp::Reverse(event.timestamp_ms));
        items.push(GridBody::MonthTiles(events, AttachmentKind::Video));
    }
    items
}

fn media_tile_size(width: Dp, min: Dp) -> Dp {
    let gutter = Dp(2.0).0.max(0.0);
    let usable = (width.0 - gutter * 4.0).max(min.0);
    let tile = ((usable / 3.0).floor()).clamp(min.0, width.0);
    Dp(tile)
}

fn month_tiles(
    store: &Rc<Store>,
    selected: &Rc<Signal<Vec<String>>>,
    events: Vec<MessageEvent>,
    kind: Option<AttachmentKind>,
    width: Dp,
) -> View {
    let tile = media_tile_size(width, Dp(110.0));
    let shape = Dp(8.0);
    let mut children = Vec::new();
    for event in events {
        let is_sel = selected.get().contains(&event.item_id);
        let selected2 = selected.clone();
        let viewer_store = store.clone();
        let id = event.item_id.clone();
        let is_image = kind.is_some_and(|k| k == AttachmentKind::Image);
        let handle = thumb(store, &event);
        let image = match handle {
            Some(h) => {
                Image(Modifier::new().fill_max_size(), h).image_fit(repose_core::ImageFit::Cover)
            }
            None => Box(Modifier::new()
                .fill_max_size()
                .background(theme().surface_container))
            .child(Icon(Symbols::image).size(Sp(24.0))),
        };
        let mut cell = Vec::new();
        if kind == Some(AttachmentKind::Video) {
            cell.push(
                Box(Modifier::new()
                    .absolute()
                    .align_self(AlignSelf::CENTER)
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(
                    Center(
                        Modifier::new()
                            .size(Dp(20.0), Dp(20.0))
                            .clip_rounded(Dp(10.0))
                            .background(theme().on_surface.with_alpha_f32(0.6)),
                    )
                    .child(
                        Icon(Symbols::play_arrow_filled)
                            .size(Sp(12.0))
                            .color(theme().surface),
                    ),
                ),
            );
            if let Some(duration) = event.attachment.as_ref().and_then(|a| a.duration_ms) {
                let th = theme();
                cell.push(
                    Box(Modifier::new()
                        .absolute()
                        .offset_right(Dp(4.0))
                        .offset_bottom(Dp(4.0)))
                    .child(
                        Box(Modifier::new()
                            .clip_rounded(Dp(4.0))
                            .background(th.on_surface.with_alpha_f32(0.7))
                            .padding_values(repose_core::PaddingValues {
                                left: Dp(4.0),
                                right: Dp(4.0),
                                top: Dp(2.0),
                                bottom: Dp(2.0),
                            }))
                        .child(
                            Text(format::format_duration(duration))
                                .size(th.typography.label_small)
                                .color(th.surface),
                        ),
                    ),
                );
            }
        }
        if is_sel {
            cell.push(Box(Modifier::new()
                .fill_max_size()
                .background(theme().primary.with_alpha_f32(0.28))
                .border(Dp(2.0), theme().primary, shape)));
        }
        children.push(
            Box(Modifier::new()
                .width(tile)
                .height(tile)
                .clip_rounded(shape)
                .background(theme().surface_container_low)
                .on_click(move || {
                    if is_image {
                        selected2.set(Vec::new());
                        viewer_store.viewer_event_id.set(Some(id.clone()));
                    } else {
                        let mut ids = selected2.get();
                        if ids.contains(&id) {
                            ids.retain(|x| x != &id)
                        } else {
                            ids.push(id.clone())
                        }
                        selected2.set(ids);
                    }
                }))
            .child(ZStack(Modifier::new().fill_max_size()).child((image, cell))),
        );
    }
    Row(Modifier::new().fill_max_width().gap(Dp(2.0))).with_children(children)
}

pub fn media_gallery_screen(store: Rc<Store>, room_id: String) -> View {
    let events = store.media_gallery_events.get();
    let selected = remember_with_key(format!("gallery:selected:{room_id}"), || {
        signal(Vec::<String>::new())
    });
    let tab = remember_with_key("gallery:tab", || signal(0usize));
    let current = tab.get();
    let tab_values = [Tab::Images, Tab::Videos, Tab::Files, Tab::Links];
    let chosen = tab_values[current];
    let selection = selected.get();
    let counts = [
        events
            .iter()
            .filter(|e| media_kind(e) == Some(AttachmentKind::Image))
            .count(),
        events
            .iter()
            .filter(|e| media_kind(e) == Some(AttachmentKind::Video))
            .count(),
        events
            .iter()
            .filter(|e| media_kind(e) == Some(AttachmentKind::File))
            .count(),
        events
            .iter()
            .filter(|e| {
                !e.body.trim().is_empty()
                    && e.attachment.is_none()
                    && (e.body.contains("http://") || e.body.contains("https://"))
            })
            .count(),
    ];
    let tab_view = surface_tabs(
        current,
        tab_values
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    l10n::text_with(
                        "media_tab_count",
                        &[&format!("{t:?}"), &counts[i].to_string()],
                    ),
                    None,
                )
            })
            .collect(),
        {
            let t = tab.clone();
            move |i| t.set(i)
        },
        SecondaryTabRow,
    );
    let filtered: Vec<MessageEvent> = events
        .into_iter()
        .filter(|e| match chosen {
            Tab::Images => media_kind(e) == Some(AttachmentKind::Image),
            Tab::Videos => media_kind(e) == Some(AttachmentKind::Video),
            Tab::Files => media_kind(e) == Some(AttachmentKind::File),
            Tab::Links => {
                e.attachment.is_none()
                    && (e.body.contains("http://") || e.body.contains("https://"))
            }
        })
        .collect();
    let shows_thumbnails = matches!(chosen, Tab::Images | Tab::Videos);
    let grouped: Rc<Vec<(String, Vec<MessageEvent>, AttachmentKind)>> = Rc::new(
        gallery_grid_items(filtered.clone())
            .into_iter()
            .map(|body| match body {
                GridBody::MonthTiles(events, kind) => {
                    let month = events
                        .first()
                        .map(|event| month_label(event.timestamp_ms))
                        .unwrap_or_default();
                    (month, events, kind)
                }
                GridBody::Files | GridBody::Links => {
                    (String::new(), Vec::new(), AttachmentKind::File)
                }
            })
            .filter(|(_, events, _)| !events.is_empty())
            .collect(),
    );
    let grid_store = store.clone();
    let grid_selected = selected.clone();
    let body: View = if shows_thumbnails && grouped.is_empty() {
        crate::components::core::empty_state(
            Icon(Symbols::image).size(Sp(48.0)),
            l10n::text("no_media_found"),
            None,
            None,
        )
    } else if shows_thumbnails {
        let grid_room = room_id.clone();
        BoxWithConstraints(Modifier::new().fill_max_size(), move |bounds| {
            let grid = BoxWithConstraints(
                Modifier::new().fill_max_width().max_width(bounds.max_width),
                {
                    let grouped = grouped.clone();
                    let grid_store = grid_store.clone();
                    let grid_selected = grid_selected.clone();
                    let grid_room = grid_room.clone();
                    move |row| {
                        let tile = media_tile_size(row.max_width, Dp(110.0));
                        let mut children = Vec::new();
                        for (month, events, kind) in grouped.iter().cloned() {
                            children.push(
                                Box(Modifier::new()
                                    .fill_max_width()
                                    .padding_values(crate::components::core::pad_v(Dp(8.0))))
                                .child(
                                    Text(month.clone())
                                        .size(theme().typography.title_small)
                                        .color(theme().on_surface_variant),
                                ),
                            );
                            children.push(month_tiles(
                                &grid_store,
                                &grid_selected,
                                events,
                                Some(kind),
                                tile,
                            ));
                        }
                        scrolling(
                            &format!("gallery:grid:{grid_room}"),
                            Column(Modifier::new().fill_max_width().gap(Dp(2.0)))
                                .with_children(children),
                        )
                    }
                },
            );
            Box(Modifier::new().fill_max_size()).child(grid)
        })
    } else {
        let mut items = Vec::new();
        for e in &filtered {
            let label = e
                .attachment
                .as_ref()
                .and_then(|a| a.file_name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| e.body.clone());
            let selected_list = selected.clone();
            let id = e.item_id.clone();
            let selected_here = selection.contains(&id);
            items.push(action_row(
                label,
                Some(format::format_pinned_timestamp(
                    e.timestamp_ms,
                    store.settings.get().use_24_hour_time,
                )),
                if selected_here {
                    Symbols::check_circle
                } else {
                    Symbols::description
                },
                move || {
                    let mut ids = selected_list.get();
                    if ids.contains(&id) {
                        ids.retain(|x| x != &id)
                    } else {
                        ids.push(id.clone())
                    }
                    selected_list.set(ids);
                },
            ));
        }
        if items.is_empty() {
            items.push(Text(l10n::text(if chosen == Tab::Links {
                "no_links_found"
            } else {
                "no_files_found"
            })));
        }
        scrolling("gallery:list", rows(items))
    };
    let action_button = |icon, label: String, click: Rc<dyn Fn()>| {
        TextButton(
            Modifier::new(),
            move || click(),
            ButtonConfig {
                content_padding: Some(ButtonDefaults::CONTENT_PADDING),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                    Icon(icon).size(Sp(24.0)),
                    Text(label)
                        .size(theme().typography.label_small)
                        .single_line(),
                ))
            },
        )
    };
    let mut bar_actions = vec![];
    {
        let share_store = store.clone();
        let share_ids = selected.clone();
        let share_events = filtered.clone();
        bar_actions.push(action_button(
            Symbols::share,
            l10n::text("share"),
            Rc::new(move || {
                let ids = share_ids.get();
                let mut shared = false;
                for event in share_events.iter().filter(|e| ids.contains(&e.item_id)) {
                    if let Some(att) = &event.attachment {
                        let _ = share_store.commands.send(Command::DownloadAttachment {
                            key: att.mxc_uri.clone(),
                            attachment: att.clone(),
                            destination: crate::store::AttachmentDownload::Share(
                                att.mime
                                    .clone()
                                    .unwrap_or_else(|| "application/octet-stream".to_owned()),
                            ),
                        });
                        shared = true;
                    }
                }
                if shared {
                    share_ids.set(Vec::new());
                } else {
                    crate::app::show_snackbar(l10n::text("failed_to_prepare_files_for_sharing"));
                }
            }),
        ));
        let forward_store = store.clone();
        let forward_ids = selected.clone();
        let forward_room = room_id.clone();
        bar_actions.push(action_button(
            Symbols::forward,
            l10n::text("forward"),
            Rc::new(move || {
                let selected = forward_ids.get();
                let ids: Vec<_> = forward_store
                    .media_gallery_events
                    .get()
                    .into_iter()
                    .filter(|event| selected.contains(&event.item_id) && !event.event_id.is_empty())
                    .map(|event| event.event_id)
                    .collect();
                if !ids.is_empty() {
                    forward_store.push_route(crate::store::Route::ForwardPicker {
                        room_id: forward_room.clone(),
                        event_ids: ids,
                    });
                    forward_ids.set(Vec::new());
                }
            }),
        ));
        let download_store = store.clone();
        let download_ids = selected.clone();
        bar_actions.push(action_button(
            Symbols::download,
            l10n::text("download"),
            Rc::new(move || {
                let ids = download_ids.get();
                let mut count = 0u64;
                for event in download_store
                    .media_gallery_events
                    .get()
                    .iter()
                    .filter(|e| ids.contains(&e.item_id))
                {
                    if let Some(att) = &event.attachment {
                        count += 1;
                        let _ = download_store.commands.send(Command::DownloadAttachment {
                            key: att.mxc_uri.clone(),
                            attachment: att.clone(),
                            destination: crate::store::AttachmentDownload::reveal(att),
                        });
                    }
                }
                crate::app::show_snackbar(l10n::text_count("downloaded_n_files", count));
                download_ids.set(Vec::new());
            }),
        ));
    }
    let bar = if selection.is_empty() {
        toolbar_with_colors(
            &store,
            l10n::text("media_files"),
            vec![],
            screen_app_bar_colors(),
        )
    } else {
        TopAppBar(
            Text(l10n::text_count("n_selected", selection.len() as u64)),
            None,
            Some(crate::components::core::icon_button(Symbols::close, {
                let s = selected.clone();
                move || s.set(Vec::new())
            })),
            vec![crate::components::core::icon_button(Symbols::select_all, {
                let s = selected.clone();
                let all_ids: Vec<String> = filtered.iter().map(|e| e.item_id.clone()).collect();
                move || s.set(all_ids.clone())
            })],
            TopAppBarConfig {
                colors: TopAppBarColors {
                    container_color: theme().primary_container,
                    scrolled_container_color: theme().primary_container,
                    ..TopAppBarColors::default()
                },
                ..Default::default()
            },
        )
    };
    let action_bar = AnimatedVisibility(
        !selection.is_empty(),
        Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width(),
                color: theme().surface_container,
                tonal_elevation: Dp(3.0),
                shape_radius: Dp::ZERO,
                ..Default::default()
            },
            move || {
                Row(Modifier::new()
                    .fill_max_width()
                    .padding(Dp(8.0))
                    .justify_content(JustifyContent::SPACE_EVENLY))
                .with_children(bar_actions)
            },
        ),
        AnimatedVisibilityConfig {
            key: "gallery:selection-actions".into(),
            enter: EnterTransition::expand_vertically().and(EnterTransition::fade_in()),
            exit: ExitTransition::shrink_vertically().and(ExitTransition::fade_out()),
            ..Default::default()
        },
    );
    ZStack(Modifier::new().fill_max_size()).with_children(vec![
        screen_page(
            bar,
            Column(Modifier::new().fill_max_size()).child((
                tab_view,
                Box(Modifier::new().fill_max_width().weight(1.0)).child(body),
            )),
            Some(action_bar),
        ),
        crate::components::image_viewer::image_viewer(store.clone(), filtered.clone()),
    ])
}
