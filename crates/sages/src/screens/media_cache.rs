use std::rc::Rc;

use repose_core::{FontWeight, PaddingValues, prelude::*};
use repose_material::{
    Icon,
    material3::{
        Button, ButtonColors, ButtonConfig, Checkbox, CheckboxConfig, CircularProgressIndicator,
        CircularProgressIndicatorConfig, CircularWavyProgressIndicator, Dialog, DialogProperties,
        DialogState, DropdownMenu, DropdownMenuConfig, DropdownMenuEntry, DropdownMenuItem,
        IconButton, IconButtonConfig, ListItem, MenuState, OutlinedButton, Surface, SurfaceConfig,
        TextButton, TopAppBar, TopAppBarConfig,
    },
};
use repose_ui::*;

use super::layout::*;
use crate::{
    components::{
        core::{icon_button, list_item_divider, pad_hv},
        format,
    },
    l10n,
    store::{Command, Store},
    symbols::Symbols,
};

#[derive(Clone)]
enum MediaFilter {
    Kind(String),
    Room(String),
}

fn media_kind_label(kind: &str) -> String {
    match kind {
        "image" => l10n::text("media_cache_images"),
        "video" => l10n::text("media_cache_videos"),
        "audio" => l10n::text("media_cache_audio"),
        "file" => l10n::text("files"),
        _ => l10n::text("media_cache_other"),
    }
}

fn media_items_dialog(
    store: Rc<Store>,
    state: Rc<DialogState>,
    filter: Option<MediaFilter>,
    selected: Rc<repose_core::Signal<Vec<String>>>,
    confirm_state: Rc<DialogState>,
) -> View {
    let th = theme();
    let media = store.media_items.get();
    let rooms = store.rooms.get();
    let filtered: Vec<_> = media
        .iter()
        .filter(|item| match &filter {
            Some(MediaFilter::Kind(kind)) => &item.kind == kind,
            Some(MediaFilter::Room(room)) => &item.room_id == room,
            None => true,
        })
        .cloned()
        .collect();
    let title = match &filter {
        Some(MediaFilter::Kind(kind)) => {
            l10n::text_with("media_cache_media_list_type", &[&media_kind_label(kind)])
        }
        Some(MediaFilter::Room(room)) => l10n::text_with(
            "media_cache_media_list_in_chat",
            &[&rooms
                .iter()
                .find(|entry| &entry.room_id == room)
                .map(|entry| entry.name.clone())
                .unwrap_or_else(|| room.clone())],
        ),
        None => l10n::text("media_cache_media_list"),
    };
    let selected_list = selected.get();
    let selected_bytes: u64 = filtered
        .iter()
        .filter(|item| selected_list.contains(&item.uri))
        .map(|item| item.size)
        .sum();

    let mut rows: Vec<View> = Vec::new();
    for item in &filtered {
        let selection = selected.clone();
        let uri = item.uri.clone();
        let is_selected = selected_list.contains(&uri);
        let room_name = if matches!(filter, Some(MediaFilter::Room(_))) {
            None
        } else {
            rooms
                .iter()
                .find(|entry| entry.room_id == item.room_id)
                .map(|entry| entry.name.clone())
        };
        let mut detail = media_kind_label(&item.kind);
        if let Some(name) = room_name {
            detail.push_str(" · ");
            detail.push_str(&name);
        }
        let body = if item.body.trim().is_empty() {
            media_kind_label(&item.kind)
        } else {
            item.body.clone()
        };
        let size = format::format_bytes(item.size);
        let click_store = selection.clone();
        let click_uri = uri.clone();
        rows.push(
            Column(Modifier::new().fill_max_width()).child((
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::CENTER)
                    .on_click({
                        let selection = click_store.clone();
                        let uri = click_uri.clone();
                        move || {
                            let mut ids = selection.get();
                            if ids.contains(&uri) {
                                ids.retain(|value| value != &uri);
                            } else {
                                ids.push(uri.clone());
                            }
                            selection.set(ids);
                        }
                    }))
                .child((
                    Checkbox(
                        is_selected,
                        move |_| {
                            let mut ids = selection.get();
                            if ids.contains(&uri) {
                                ids.retain(|value| value != &uri);
                            } else {
                                ids.push(uri.clone());
                            }
                            selection.set(ids);
                        },
                        CheckboxConfig::default(),
                    ),
                    Column(Modifier::new().weight(1.0)).child((
                        Text(body)
                            .size(th.typography.body_large)
                            .single_line()
                            .overflow_ellipsize(),
                        Text(detail)
                            .size(th.typography.body_small)
                            .color(th.on_surface_variant)
                            .single_line()
                            .overflow_ellipsize(),
                    )),
                    Text(size)
                        .size(th.typography.label_large)
                        .font_weight(FontWeight::MEDIUM),
                )),
                list_item_divider(),
            )),
        );
    }

    let bar = TopAppBar(
        Text(title),
        None,
        Some(IconButton(
            Icon(Symbols::close).size(Sp(24.0)),
            {
                let dialog = state.clone();
                move || dialog.dismiss()
            },
            IconButtonConfig::default(),
        )),
        vec![],
        TopAppBarConfig::default(),
    );
    let select_all = selected.clone();
    let all_uris: Vec<String> = filtered.iter().map(|item| item.uri.clone()).collect();
    let bottom = Surface(
        SurfaceConfig {
            shadow_elevation: Dp(3.0),
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                .align_items(AlignItems::CENTER))
            .child((
                TextButton(
                    Modifier::new(),
                    {
                        let selection = select_all.clone();
                        let uris = all_uris.clone();
                        move || selection.set(uris.clone())
                    },
                    ButtonConfig::default(),
                    || Text(l10n::text("media_cache_select_all")),
                ),
                Box(Modifier::new().weight(1.0)),
                TextButton(
                    Modifier::new(),
                    {
                        let confirm = confirm_state.clone();
                        move || confirm.show()
                    },
                    ButtonConfig {
                        enabled: !selected_list.is_empty(),
                        ..Default::default()
                    },
                    move || {
                        Text(l10n::text_with(
                            "media_cache_delete_selected",
                            &[&format::format_bytes(selected_bytes)],
                        ))
                    },
                ),
            ))
        },
    );

    Dialog(
        state,
        Modifier::new(),
        DialogProperties {
            use_platform_default_width: false,
            ..Default::default()
        },
        Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_size(),
                color: th.surface,
                ..Default::default()
            },
            move || {
                super::layout::page(
                    bar,
                    if filtered.is_empty() {
                        Box(Modifier::new().fill_max_size()).child(
                            Text(l10n::text("media_cache_no_media"))
                                .size(th.typography.body_large)
                                .color(th.on_surface_variant),
                        )
                    } else {
                        super::layout::scrolling(
                            "media:items",
                            Column(Modifier::new().fill_max_width()).with_children(rows),
                        )
                    },
                    Some(bottom),
                )
            },
        ),
    )
}

fn share_bar(bytes: u64, total: u64) -> View {
    let fraction = if total == 0 {
        0.0
    } else {
        (bytes as f32 / total as f32).clamp(0.0, 1.0)
    };
    Box(Modifier::new()
        .fill_max_width()
        .height(Dp(4.0))
        .clip_rounded(Dp(2.0))
        .background(theme().surface_variant))
    .child(Box(Modifier::new()
        .fill_max_width_frac(fraction)
        .fill_max_height()
        .clip_rounded(Dp(2.0))
        .background(theme().primary)))
}

fn summary_card(
    total: u64,
    limit: u64,
    overview: Option<sages_core::MediaCacheOverview>,
    loading: bool,
) -> View {
    let used = format::format_bytes(total);
    let known = overview
        .as_ref()
        .and_then(|overview| overview.store_bytes)
        .is_some();
    let ratio = if limit > 0 && known {
        (total as f32 / limit as f32).min(1.0)
    } else if known {
        1.0
    } else {
        0.0
    };
    let limit_text = if limit == 0 {
        l10n::text("media_cache_unlimited")
    } else {
        l10n::text_with("media_cache_of_limit", &[&format::format_bytes(limit)])
    };
    Surface(
        SurfaceConfig {
            modifier: Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    left: Dp(16.0),
                    right: Dp(16.0),
                    top: Dp(24.0),
                    bottom: Dp(24.0),
                }),
            color: theme().surface_container_low,
            shape_radius: Dp(16.0),
            ..Default::default()
        },
        move || {
            let mut children: Vec<View> = vec![if loading {
                ZStack(Modifier::new().size(Dp(180.0), Dp(180.0))).child(
                    Center(Modifier::new().fill_max_size())
                        .child(CircularWavyProgressIndicator(None, Default::default())),
                )
            } else {
                ZStack(Modifier::new().size(Dp(180.0), Dp(180.0))).child((
                    Center(Modifier::new().fill_max_size()).child(CircularProgressIndicator(
                        Some(ratio),
                        CircularProgressIndicatorConfig {
                            modifier: Modifier::new().scale(4.5),
                            arc_gradient: Some((theme().primary, theme().tertiary)),
                            ..Default::default()
                        },
                    )),
                    Center(Modifier::new().fill_max_size()).child(
                        Column(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(2.0))).child(
                            (
                                Text(used.clone())
                                    .size(theme().typography.headline_medium)
                                    .font_weight(FontWeight::BOLD),
                                Text(l10n::text("media_cache_storage_used"))
                                    .size(theme().typography.label_large)
                                    .color(theme().on_surface_variant),
                                Text(limit_text.clone())
                                    .size(theme().typography.label_small)
                                    .color(theme().on_surface_variant),
                            ),
                        ),
                    ),
                ))
            }];
            if let Some(overview) = &overview {
                let mut stats: Vec<(String, String)> = Vec::new();
                if let Some(bytes) = overview.store_bytes {
                    stats.push((
                        format::format_bytes(bytes),
                        l10n::text("media_cache_downloaded_media"),
                    ));
                }
                if let Some(bytes) = overview.event_bytes {
                    stats.push((format::format_bytes(bytes), l10n::text("messages")));
                }
                stats.push((
                    format::format_bytes(overview.thumbnail_bytes),
                    l10n::text("media_cache_thumbnails"),
                ));
                let cells: Vec<View> = stats
                    .into_iter()
                    .map(|(value, label)| {
                        Column(Modifier::new().weight(1.0).align_items(AlignItems::CENTER)).child((
                            Text(value)
                                .size(theme().typography.title_medium)
                                .font_weight(FontWeight::SEMI_BOLD),
                            Text(label)
                                .size(theme().typography.label_small)
                                .color(theme().on_surface_variant),
                        ))
                    })
                    .collect();
                children.push(
                    Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                        Box(Modifier::new()
                            .fill_max_width()
                            .height(Dp(1.0))
                            .background(theme().outline_variant)),
                        Row(Modifier::new().fill_max_width()).with_children(cells),
                    )),
                );
            }
            Column(
                Modifier::new()
                    .fill_max_width()
                    .align_items(AlignItems::CENTER),
            )
            .with_children(children)
        },
    )
}

fn clear_uris(store: &Store, uris: Vec<String>) {
    let _ = store.commands.send(Command::ClearMediaUris { uris });
}

fn confirm_dialog(
    state: Rc<DialogState>,
    title: String,
    body: String,
    confirm_label: String,
    on_confirm: Rc<dyn Fn()>,
) -> View {
    Dialog(
        state.clone(),
        Modifier::new(),
        DialogProperties::default(),
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().padding(Dp(20.0)),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Text(title.clone())
                        .size(theme().typography.title_medium)
                        .font_weight(FontWeight::SEMI_BOLD),
                    Text(body.clone())
                        .size(theme().typography.body_medium)
                        .color(theme().on_surface_variant),
                    Row(Modifier::new()
                        .fill_max_width()
                        .gap(Dp(8.0))
                        .justify_content(JustifyContent::FLEX_END))
                    .child({
                        let dismiss = state.clone();
                        let confirm = on_confirm.clone();
                        (
                            TextButton(
                                Modifier::new(),
                                move || dismiss.dismiss(),
                                Default::default(),
                                || Text(l10n::text("cancel")),
                            ),
                            TextButton(
                                Modifier::new(),
                                move || {
                                    confirm();
                                    state.dismiss();
                                },
                                Default::default(),
                                move || Text(confirm_label.clone()),
                            ),
                        )
                    }),
                ))
            },
        ),
    )
}

pub fn media_cache_screen(store: Rc<Store>) -> View {
    let media = store.media_items.get();
    let is_loading = store.media_cache_loading.get();
    let overview = store.media_overview.get();
    let total: u64 = overview
        .as_ref()
        .map(|o| o.store_bytes.unwrap_or(0) + o.thumbnail_bytes + o.event_bytes.unwrap_or(0))
        .unwrap_or_else(|| media.iter().map(|item| item.size).sum());
    let rooms = store.rooms.get();
    let room_name = |id: &str| {
        rooms
            .iter()
            .find(|room| room.room_id == id)
            .map(|room| room.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    let keep_days = remember_with_key("media:keep-days", || signal(0u64));
    let cache_limit = remember_with_key("media:cache-limit", || signal(0u64));
    let max_file = remember_with_key("media:max-file", || signal(0u64));
    let keep_options: Vec<u64> = vec![0, 7, 30, 90];
    let limit_options: Vec<u64> = vec![0, 200, 500, 1024, 2048];
    let file_options: Vec<u64> = vec![0, 10, 25, 50, 100];
    let cycle = |current: u64, options: &[u64]| -> u64 {
        let index = options
            .iter()
            .position(|value| *value == current)
            .unwrap_or(0);
        options[(index + 1) % options.len()]
    };

    let older_state = remember_with_key("media:clear-older-dialog", DialogState::new);
    let above_state = remember_with_key("media:clear-above-dialog", DialogState::new);
    let older_menu = remember_with_key("media:clear-older-menu", MenuState::new);
    let above_menu = remember_with_key("media:clear-above-menu", MenuState::new);
    let older_days = remember_with_key("media:clear-older-days", || signal(30u64));
    let above_mb = remember_with_key("media:clear-above-mb", || signal(25u64));
    let media_list_state = remember_with_key("media:list-dialog", DialogState::new);
    let media_filter = remember_with_key("media:list-filter", || signal(None::<MediaFilter>));
    let selected_uris = remember_with_key("media:list-selected", || signal(Vec::<String>::new()));
    let delete_confirm = remember_with_key("media:list-delete-confirm", DialogState::new);

    let mut body: Vec<View> = vec![summary_card(
        total,
        cache_limit.get() * 1024 * 1024,
        overview,
        is_loading,
    )];

    let mut types: Vec<(String, u64, usize)> = Vec::new();
    for item in &media {
        if let Some(entry) = types.iter_mut().find(|entry| entry.0 == item.kind) {
            entry.1 += item.size;
            entry.2 += 1;
        } else {
            types.push((item.kind.clone(), item.size, 1));
        }
    }
    types.sort_by(|a, b| b.1.cmp(&a.1));
    let mut type_rows: Vec<View> = vec![
        Text(l10n::text_with(
            "media_cache_by_type_count",
            &[&if media.len() == 1 {
                l10n::text("media_cache_item")
            } else {
                l10n::text_with("media_cache_items", &[&media.len().to_string()])
            }],
        ))
        .size(theme().typography.title_medium)
        .font_weight(FontWeight::MEDIUM)
        .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(4.0)))),
    ];
    for (kind, bytes, count) in &types {
        let label = match kind.as_str() {
            "image" => l10n::text("media_cache_images"),
            "video" => l10n::text("media_cache_videos"),
            "audio" => l10n::text("media_cache_audio"),
            _ => l10n::text("media_cache_other"),
        };
        let detail = l10n::text_with("media_cache_items", &[&count.to_string()]);
        let clear = store.clone();
        let clear_kind = kind.clone();
        let open_filter = media_filter.clone();
        let open_list = media_list_state.clone();
        let open_kind = kind.clone();
        type_rows.push(
            Row(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER))
            .child((
                Column(Modifier::new().weight(1.0).gap(Dp(4.0)).on_click(move || {
                    open_filter.set(Some(MediaFilter::Kind(open_kind.clone())));
                    open_list.show();
                }))
                .child((
                    Text(label).size(theme().typography.body_large),
                    share_bar(*bytes, total),
                    Text(format!("{} · {}", format::format_bytes(*bytes), detail))
                        .size(theme().typography.body_small)
                        .color(theme().on_surface_variant),
                )),
                icon_button(Symbols::delete, move || {
                    let _ = clear.commands.send(Command::ClearMediaType {
                        kind: clear_kind.clone(),
                    });
                }),
            )),
        );
    }
    body.push(Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width().padding(Dp(8.0)),
            color: theme().surface_container_low,
            shape_radius: Dp(16.0),
            ..Default::default()
        },
        move || Column(Modifier::new().fill_max_width()).with_children(type_rows.clone()),
    ));

    let mut usage: Vec<(String, u64, usize)> = Vec::new();
    for item in &media {
        if let Some(entry) = usage.iter_mut().find(|entry| entry.0 == item.room_id) {
            entry.1 += item.size;
            entry.2 += 1;
        } else {
            usage.push((item.room_id.clone(), item.size, 1));
        }
    }
    usage.sort_by(|a, b| b.1.cmp(&a.1));
    if !usage.is_empty() {
        let mut chat_rows: Vec<View> = vec![
            Text(l10n::text("media_cache_by_chat"))
                .size(theme().typography.title_medium)
                .font_weight(FontWeight::MEDIUM)
                .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(4.0)))),
        ];
        for (id, bytes, count) in &usage {
            let clear = store.clone();
            let room = id.clone();
            let open_filter = media_filter.clone();
            let open_list = media_list_state.clone();
            let open_room = id.clone();
            chat_rows.push(ListItem(
                room_name(id),
                Some(format!(
                    "{} · {}",
                    format::format_bytes(*bytes),
                    l10n::text_with("media_cache_items", &[&count.to_string()])
                )),
                None,
                None,
                Some(icon_button(Symbols::delete, move || {
                    let _ = clear.commands.send(Command::ClearMediaCache {
                        room_id: Some(room.clone()),
                    });
                })),
                Some(Rc::new(move || {
                    open_filter.set(Some(MediaFilter::Room(open_room.clone())));
                    open_list.show();
                })),
                None,
                Default::default(),
            ));
            chat_rows.push(share_bar(*bytes, total));
        }
        body.push(Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width().padding(Dp(8.0)),
                color: theme().surface_container_low,
                shape_radius: Dp(16.0),
                ..Default::default()
            },
            move || Column(Modifier::new().fill_max_width()).with_children(chat_rows.clone()),
        ));
    }

    body.push(list_item_divider());
    let keep = keep_days.get();
    let limit = cache_limit.get();
    let max = max_file.get();
    let keep_store = keep_days.clone();
    let keep_label = if keep == 0 {
        l10n::text("media_cache_keep_forever")
    } else {
        l10n::text_with("media_cache_days", &[&keep.to_string()])
    };
    let keep_button_label = keep_label.clone();
    body.push(ListItem(
        l10n::text("media_cache_keep_media"),
        Some(keep_label),
        None,
        None,
        Some(TextButton(
            Modifier::new(),
            move || keep_store.set(cycle(keep_store.get(), &keep_options)),
            ButtonConfig::default(),
            move || Text(keep_button_label.clone()),
        )),
        None,
        None,
        Default::default(),
    ));
    let limit_store = cache_limit.clone();
    let limit_label = if limit == 0 {
        l10n::text("media_cache_unlimited")
    } else {
        format::format_bytes(limit * 1024 * 1024)
    };
    let limit_button_label = limit_label.clone();
    body.push(ListItem(
        l10n::text("media_cache_cache_limit"),
        Some(limit_label),
        None,
        None,
        Some(TextButton(
            Modifier::new(),
            move || limit_store.set(cycle(limit_store.get(), &limit_options)),
            ButtonConfig::default(),
            move || Text(limit_button_label.clone()),
        )),
        None,
        None,
        Default::default(),
    ));
    let max_store = max_file.clone();
    let max_label = if max == 0 {
        l10n::text("media_cache_unlimited")
    } else {
        format::format_bytes(max * 1024 * 1024)
    };
    let max_button_label = max_label.clone();
    body.push(ListItem(
        l10n::text("media_cache_max_file"),
        Some(max_label),
        None,
        None,
        Some(TextButton(
            Modifier::new(),
            move || max_store.set(cycle(max_store.get(), &file_options)),
            ButtonConfig::default(),
            move || Text(max_button_label.clone()),
        )),
        None,
        None,
        Default::default(),
    ));

    body.push(list_item_divider());
    let mut older_entries = Vec::new();
    for days in [7u64, 30, 90] {
        let days_signal = older_days.clone();
        let dialog = older_state.clone();
        older_entries.push(DropdownMenuEntry::Item(DropdownMenuItem::new(
            l10n::text_with("media_cache_days", &[&days.to_string()]),
            move || {
                days_signal.set(days);
                dialog.show();
            },
        )));
    }
    body.push(DropdownMenu(
        older_menu.clone(),
        Modifier::new().fill_max_width(),
        OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let menu = older_menu.clone();
                move || menu.open()
            },
            ButtonConfig::default(),
            || Text(l10n::text("media_cache_clear_older")),
        ),
        older_entries,
        DropdownMenuConfig::default(),
    ));
    let mut above_entries = Vec::new();
    for megabytes in [5u64, 10, 25, 50, 100] {
        let size_signal = above_mb.clone();
        let dialog = above_state.clone();
        above_entries.push(DropdownMenuEntry::Item(DropdownMenuItem::new(
            format::format_bytes(megabytes * 1024 * 1024),
            move || {
                size_signal.set(megabytes);
                dialog.show();
            },
        )));
    }
    body.push(DropdownMenu(
        above_menu.clone(),
        Modifier::new().fill_max_width(),
        OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let menu = above_menu.clone();
                move || menu.open()
            },
            ButtonConfig::default(),
            || Text(l10n::text("media_cache_clear_above")),
        ),
        above_entries,
        DropdownMenuConfig::default(),
    ));

    let clear_store = store.clone();
    let media_for_older = media.clone();
    let older = older_days.get();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    let older_uris: Vec<String> = media_for_older
        .iter()
        .filter(|item| {
            item.timestamp_ms > 0 && now.saturating_sub(item.timestamp_ms) > older * 86_400_000
        })
        .flat_map(|item| {
            let mut uris = vec![item.uri.clone()];
            if let Some(thumb) = &item.thumbnail_uri {
                uris.push(thumb.clone());
            }
            uris
        })
        .collect();
    let older_dialog = confirm_dialog(
        older_state.clone(),
        l10n::text("media_cache_clear_older"),
        l10n::text_with("media_cache_clear_older_confirm", &[&older.to_string()]),
        l10n::text("media_cache_clear"),
        Rc::new(move || clear_uris(&clear_store, older_uris.clone())),
    );

    let clear_store = store.clone();
    let media_for_above = media.clone();
    let above = above_mb.get() * 1024 * 1024;
    let above_uris: Vec<String> = media_for_above
        .iter()
        .filter(|item| item.size > above)
        .flat_map(|item| {
            let mut uris = vec![item.uri.clone()];
            if let Some(thumb) = &item.thumbnail_uri {
                uris.push(thumb.clone());
            }
            uris
        })
        .collect();
    let above_dialog = confirm_dialog(
        above_state.clone(),
        l10n::text("media_cache_clear_above"),
        l10n::text_with(
            "media_cache_clear_above_body",
            &[&format::format_bytes(above)],
        ),
        l10n::text("media_cache_clear"),
        Rc::new(move || clear_uris(&clear_store, above_uris.clone())),
    );

    if is_loading && media.is_empty() {
        body.push(
            Center(Modifier::new().fill_max_size())
                .child(CircularWavyProgressIndicator(None, Default::default())),
        );
    }
    if media.is_empty() && !is_loading {
        body.push(crate::components::core::empty_state(
            Icon(Symbols::folder_open).size(Sp(64.0)),
            l10n::text("no_media_found"),
            None,
            None,
        ));
    }

    let media_list = media_items_dialog(
        store.clone(),
        media_list_state.clone(),
        media_filter.get(),
        selected_uris.clone(),
        delete_confirm.clone(),
    );
    let delete_store = store.clone();
    let selected_for_delete = selected_uris.clone();
    let delete_dialog = confirm_dialog(
        delete_confirm,
        l10n::text("media_cache_delete_selected_title"),
        l10n::text("media_cache_delete_selected_body"),
        l10n::text("delete"),
        Rc::new(move || {
            clear_uris(&delete_store, selected_for_delete.get());
            selected_for_delete.set(Vec::new());
        }),
    );

    let clear_all = store.clone();
    stacked(
        page(
            toolbar(&store, l10n::text("media_cache"), vec![]),
            scrolling(
                "media:cache",
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).with_children(body),
            ),
            Some(
                Box(Modifier::new().fill_max_width().padding(Dp(12.0))).child(Button(
                    Modifier::new().fill_max_width(),
                    move || {
                        let _ = clear_all
                            .commands
                            .send(Command::ClearMediaCache { room_id: None });
                    },
                    ButtonConfig {
                        colors: Some(ButtonColors {
                            container_color: theme().error,
                            content_color: theme().on_error,
                            disabled_container_color: theme().error,
                            disabled_content_color: theme().on_error,
                        }),
                        ..Default::default()
                    },
                    || Text(l10n::text("media_cache_clear_all")),
                )),
            ),
        ),
        ZStack(Modifier::new().fill_max_size()).child((
            older_dialog,
            above_dialog,
            media_list,
            delete_dialog,
        )),
    )
}
