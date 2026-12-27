use std::rc::Rc;
use web_time::Duration;

use repose_core::{
    FontWeight, PaddingValues, ProgressRangeInfo, StrokeCap, TextAlign,
    animation::{AnimationSpec, Easing},
    prelude::*,
};
use repose_material::ripple::{RippleConfig, ripple};
use repose_material::{
    Icon,
    material3::{
        AlertDialog, AlertDialogConfig, Button, ButtonColors, ButtonConfig, CardConfig, Checkbox,
        CheckboxConfig, CircularWavyProgressIndicator, Dialog, DialogProperties, DialogState,
        DividerConfig, DropdownMenu, DropdownMenuConfig, DropdownMenuEntry, DropdownMenuItem,
        ElevatedCard, HorizontalDivider, IconButton, IconButtonConfig, ListItem, ListItemConfig,
        MenuState, OutlinedButton, Surface, SurfaceConfig, TextButton, TopAppBar, TopAppBarConfig,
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
    request::Request,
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
                    .clickable()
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
                            .type_style(th.typography.body_large)
                            .single_line()
                            .overflow_ellipsize(),
                        Text(detail)
                            .type_style(th.typography.body_small)
                            .color(th.on_surface_variant)
                            .single_line()
                            .overflow_ellipsize(),
                    )),
                    Text(size)
                        .type_style(th.typography.label_large)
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
                                .type_style(th.typography.body_large)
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

fn share_bar_fraction(fraction: f32) -> View {
    let fraction = fraction.clamp(0.0, 1.0);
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

fn storage_ring(progress: f32, used: Option<String>, limit: Option<String>, loading: bool) -> View {
    let th = theme();
    let progress = repose_ui::anim::animate_f32(
        "media:storage-progress",
        progress.clamp(0.0, 1.0),
        AnimationSpec::tween(Duration::from_millis(900), Easing::FastOutSlowIn),
    );
    let center = if loading {
        CircularWavyProgressIndicator(None, Default::default())
    } else {
        Column(Modifier::new().align_items(AlignItems::CENTER)).child((
            Text(used.unwrap_or_else(|| "-".to_owned()))
                .type_style(th.typography.headline_medium)
                .font_weight(FontWeight::BOLD),
            Text(l10n::text("media_cache_storage_used"))
                .type_style(th.typography.label_large)
                .color(th.on_surface_variant),
            limit
                .into_iter()
                .map(|label| {
                    Text(label)
                        .type_style(th.typography.label_small)
                        .color(th.on_surface_variant)
                })
                .collect::<Vec<_>>(),
        ))
    };
    Center(
        Modifier::new()
            .size(Dp(180.0), Dp(180.0))
            .semantics(
                Semantics::new(Role::ProgressBar)
                    .with_progress_range(ProgressRangeInfo {
                        current: progress,
                        min: 0.0,
                        max: 1.0,
                        step: None,
                    })
                    .with_value(format!("{}%", (progress * 100.0).round() as i32)),
            )
            .draw_behind(move |scene, rect, alpha| {
                let stroke = Dp(16.0).to_px();
                let radius = (rect.w.min(rect.h) - stroke.0) * 0.5;
                let circle = Rect {
                    x: rect.x + rect.w * 0.5 - radius,
                    y: rect.y + rect.h * 0.5 - radius,
                    w: radius * 2.0,
                    h: radius * 2.0,
                };
                let arc = |sweep, brush| SceneNode::Arc {
                    rect: circle,
                    start_angle: -std::f32::consts::FRAC_PI_2,
                    sweep_angle: sweep * std::f32::consts::TAU,
                    stroke_width: stroke,
                    brush,
                    cap: StrokeCap::Round,
                };
                scene.nodes.push(arc(
                    1.0,
                    Brush::Solid(th.surface_variant.with_alpha_f32(alpha)),
                ));
                if progress > 0.001 {
                    scene.nodes.push(arc(
                        progress,
                        Brush::Sweep {
                            center: Vec2 {
                                x: radius,
                                y: radius,
                            },
                            start_color: th.primary.with_alpha_f32(alpha),
                            end_color: th.tertiary.with_alpha_f32(alpha),
                        },
                    ));
                }
            }),
    )
    .child(center)
}

fn summary_card(
    total: u64,
    limit: u64,
    overview: Option<sages_core::MediaCacheOverview>,
    loading: bool,
) -> View {
    let known = overview
        .as_ref()
        .and_then(|overview| overview.store_bytes)
        .is_some();
    let ratio = if loading || !known {
        0.0
    } else if limit > 0 {
        (total as f32 / limit as f32).min(1.0)
    } else {
        1.0
    };
    let used = known.then(|| format::format_bytes(total));
    let limit_text = (known && !loading).then(|| {
        if limit == 0 {
            l10n::text("media_cache_unlimited")
        } else {
            l10n::text_with("media_cache_of_limit", &[&format::format_bytes(limit)])
        }
    });
    Box(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            left: Dp(16.0),
            right: Dp(16.0),
            top: Dp(12.0),
            bottom: Dp(12.0),
        }))
    .child(ElevatedCard(
        CardConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
        move || {
            let mut children = vec![storage_ring(ratio, used, limit_text, loading)];
            if !loading && let Some(overview) = &overview {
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
                        Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                            Text(value)
                                .type_style(theme().typography.title_medium)
                                .font_weight(FontWeight::SEMI_BOLD),
                            Text(label)
                                .type_style(theme().typography.label_small)
                                .text_align(TextAlign::Center)
                                .color(theme().on_surface_variant),
                        ))
                    })
                    .collect();
                children.push(Box(Modifier::new().height(Dp(16.0))));
                children.push(
                    Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                        HorizontalDivider(Default::default()),
                        Row(Modifier::new()
                            .fill_max_width()
                            .justify_content(JustifyContent::SPACE_EVENLY))
                        .with_children(cells),
                    )),
                );
            }
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(pad_hv(Dp(16.0), Dp(24.0)))
                    .align_items(AlignItems::CENTER),
            )
            .with_children(children)
        },
    ))
}

fn clear_uris(store: &Store, uris: Vec<String>) {
    let _ = store.commands.send(Command::ClearMediaUris { uris });
}

fn confirm_dialog(
    state: Rc<DialogState>,
    title: String,
    body: String,
    destructive: bool,
    on_confirm: Rc<dyn Fn()>,
) -> View {
    let th = theme();
    let dismiss = state.clone();
    let confirm = on_confirm.clone();
    AlertDialog(
        state.clone(),
        Text(title).type_style(th.typography.headline_small),
        Text(body).type_style(th.typography.body_medium),
        Button(
            Modifier::new(),
            move || {
                confirm();
                dismiss.dismiss();
            },
            ButtonConfig {
                colors: destructive.then_some(ButtonColors {
                    container_color: th.error,
                    content_color: th.on_error,
                    disabled_container_color: th.error,
                    disabled_content_color: th.on_error,
                }),
                ..Default::default()
            },
            || Text(l10n::text("confirm")),
        ),
        Some(TextButton(
            Modifier::new(),
            {
                let dismiss = state.clone();
                move || dismiss.dismiss()
            },
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: th.surface,
            ..Default::default()
        },
    )
}

fn media_count_label(count: usize) -> String {
    if count == 1 {
        l10n::text("media_cache_item")
    } else {
        l10n::text_with("media_cache_items", &[&count.to_string()])
    }
}

fn breakdown_card(title: String, rows: Vec<View>) -> View {
    let th = theme();
    Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                top: Dp(16.0),
                ..PaddingValues::default()
            }),
    )
    .child((
        Text(title)
            .type_style(th.typography.title_small)
            .color(th.on_surface_variant)
            .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0)))),
        Box(Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(Dp(16.0), Dp::ZERO)))
        .child(ElevatedCard(
            CardConfig {
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
            move || Column(Modifier::new().fill_max_width()).with_children(rows),
        )),
    ))
}

fn breakdown_divider() -> View {
    HorizontalDivider(DividerConfig {
        color: theme().outline_variant,
        thickness: Dp(1.0),
        modifier: Modifier::new().padding_values(PaddingValues {
            left: Dp(16.0),
            ..PaddingValues::default()
        }),
    })
}

fn breakdown_row(
    label: String,
    detail: Option<String>,
    bytes: u64,
    total: u64,
    on_click: Rc<dyn Fn()>,
    trailing: View,
) -> View {
    let th = theme();
    let mut lines: Vec<View> = vec![
        Text(label)
            .type_style(th.typography.body_large)
            .max_lines(1)
            .overflow_ellipsize(),
    ];
    if let Some(detail) = detail {
        lines.push(
            Text(detail)
                .type_style(th.typography.body_small)
                .color(th.on_surface_variant),
        );
    }
    lines.push(Box(Modifier::new().height(Dp(8.0))));
    lines.push(share_bar_fraction(if total > 0 {
        bytes as f32 / total as f32
    } else {
        0.0
    }));
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(pad_hv(Dp(16.0), Dp(12.0)))
        .align_items(AlignItems::CENTER)
        .indication(ripple(RippleConfig::default()))
        .clickable()
        .on_click(move || on_click()))
    .child((
        Column(Modifier::new().weight(1.0)).with_children(lines),
        Box(Modifier::new().width(Dp(12.0))),
        Text(format::format_bytes(bytes))
            .type_style(th.typography.label_large)
            .font_weight(FontWeight::MEDIUM),
        Box(Modifier::new().width(Dp(4.0))),
        trailing,
    ))
}

fn option_row(
    label: String,
    current_label: String,
    options: Vec<String>,
    menu_key: String,
    enabled: bool,
    on_select: Rc<dyn Fn(usize)>,
) -> View {
    let menu = remember_with_key(menu_key, MenuState::new);
    let entries = options
        .into_iter()
        .enumerate()
        .map(|(index, text)| {
            let select = on_select.clone();
            DropdownMenuEntry::Item(DropdownMenuItem::new(text, move || select(index)))
        })
        .collect();
    let open = menu.clone();
    ListItem(
        label,
        None,
        None,
        None,
        Some(DropdownMenu(
            menu,
            Modifier::new(),
            TextButton(
                Modifier::new(),
                move || open.open(),
                ButtonConfig {
                    enabled,
                    ..Default::default()
                },
                move || {
                    Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                        Text(current_label.clone()),
                        Icon(Symbols::arrow_drop_down).size(Sp(24.0)),
                    ))
                },
            ),
            entries,
            Default::default(),
        )),
        None,
        None,
        ListItemConfig::default(),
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
    let older_state = remember_with_key("media:clear-older-dialog", DialogState::new);
    let above_state = remember_with_key("media:clear-above-dialog", DialogState::new);
    let older_menu = remember_with_key("media:clear-older-menu", MenuState::new);
    let above_menu = remember_with_key("media:clear-above-menu", MenuState::new);
    let older_days = remember_with_key("media:clear-older-days", || signal(30u64));
    let above_mb = remember_with_key("media:clear-above-mb", || signal(25u64));
    let media_list_state = remember_with_key("media:list-dialog", DialogState::new);
    let media_list_was_visible =
        remember_with_key("media:list-was-visible", || std::cell::Cell::new(false));
    let media_filter = remember_with_key("media:list-filter", || signal(None::<MediaFilter>));
    let selected_uris = remember_with_key("media:list-selected", || signal(Vec::<String>::new()));
    let media_list_visible = media_list_state.is_visible();
    if media_list_was_visible.replace(media_list_visible) && !media_list_visible {
        selected_uris.set(Vec::new());
    }
    let delete_confirm = remember_with_key("media:list-delete-confirm", DialogState::new);
    let clear_type_state = remember_with_key("media:clear-type-dialog", DialogState::new);
    let pending_type = remember_with_key("media:pending-type", || signal(None::<String>));
    let clear_chat_state = remember_with_key("media:clear-chat-dialog", DialogState::new);
    let pending_chat = remember_with_key("media:pending-chat", || signal(None::<(String, String)>));
    let clear_all_state = remember_with_key("media:clear-all-dialog", DialogState::new);
    let policy_req = remember_with_key(
        "media:retention-policy",
        Request::<sages_core::FfiMediaRetentionPolicy>::new,
    );
    let policy_save = remember_with_key("media:retention-save", Request::<()>::new);
    let policy_applied = remember_with_key("media:retention-applied", || signal(false));
    if !policy_req.pending() && policy_req.value().is_none() {
        policy_req.start(
            &store,
            |core| async move { core.media_retention_policy().await },
        );
    }
    if !policy_applied.get()
        && let Some(Ok(policy)) = policy_req.value()
    {
        keep_days.set(policy.keep_days.unwrap_or(0));
        cache_limit.set(
            policy
                .max_cache_bytes
                .map(|bytes| bytes / (1024 * 1024))
                .unwrap_or(0),
        );
        max_file.set(
            policy
                .max_file_bytes
                .map(|bytes| bytes / (1024 * 1024))
                .unwrap_or(0),
        );
        policy_applied.set(true);
    }
    if let Some(Err(error)) = policy_save.take() {
        crate::app::show_snackbar(error);
        policy_applied.set(false);
        policy_req.start(
            &store,
            |core| async move { core.media_retention_policy().await },
        );
    }
    let policy_enabled = !is_loading && !policy_save.pending();

    let mut body: Vec<View> = vec![summary_card(
        total,
        cache_limit.get() * 1024 * 1024,
        overview,
        is_loading,
    )];

    let kind_defs: [(&str, &str); 5] = [
        ("image", "media_cache_images"),
        ("video", "media_cache_videos"),
        ("audio", "media_cache_audio"),
        ("file", "files"),
        ("other", "media_cache_other"),
    ];
    let mut type_data: Vec<(String, String, u64, usize)> = Vec::new();
    for (kind, label_key) in kind_defs {
        let mut bytes = 0u64;
        let mut count = 0usize;
        for item in &media {
            if item.kind == kind {
                bytes += item.size;
                count += 1;
            }
        }
        if bytes > 0 {
            type_data.push((kind.to_string(), l10n::text(label_key), bytes, count));
        }
    }
    if !type_data.is_empty() {
        let total_count: usize = type_data.iter().map(|(_, _, _, count)| *count).sum();
        let title = if total_count > 0 {
            l10n::text_with(
                "media_cache_by_type_count",
                &[&media_count_label(total_count)],
            )
        } else {
            l10n::text("media_cache_by_type")
        };
        let mut rows: Vec<View> = Vec::new();
        for (kind, label, bytes, count) in &type_data {
            if !rows.is_empty() {
                rows.push(breakdown_divider());
            }
            let open_filter = media_filter.clone();
            let open_list = media_list_state.clone();
            let open_selected = selected_uris.clone();
            let open_kind = kind.clone();
            let pending = pending_type.clone();
            let dialog = clear_type_state.clone();
            let clear_kind = kind.clone();
            rows.push(breakdown_row(
                label.clone(),
                if *count > 0 {
                    Some(media_count_label(*count))
                } else {
                    None
                },
                *bytes,
                total,
                Rc::new(move || {
                    open_selected.set(Vec::new());
                    open_filter.set(Some(MediaFilter::Kind(open_kind.clone())));
                    open_list.show();
                }),
                IconButton(
                    Icon(Symbols::delete).size(Sp(24.0)),
                    move || {
                        pending.set(Some(clear_kind.clone()));
                        dialog.show();
                    },
                    IconButtonConfig::default(),
                )
                .semantics(
                    Semantics::new(Role::Button).with_label(l10n::text("media_cache_clear")),
                ),
            ));
        }
        body.push(breakdown_card(title, rows));
    }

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
    if !is_loading && !usage.is_empty() {
        let mut rows: Vec<View> = Vec::new();
        for (id, bytes, count) in &usage {
            if !rows.is_empty() {
                rows.push(breakdown_divider());
            }
            let open_filter = media_filter.clone();
            let open_list = media_list_state.clone();
            let open_selected = selected_uris.clone();
            let open_room = id.clone();
            let pending = pending_chat.clone();
            let dialog = clear_chat_state.clone();
            let clear_id = id.clone();
            let name = room_name(id);
            let clear_name = name.clone();
            rows.push(breakdown_row(
                name.clone(),
                Some(format!("{count} {}", l10n::text("files"))),
                *bytes,
                total,
                Rc::new(move || {
                    open_selected.set(Vec::new());
                    open_filter.set(Some(MediaFilter::Room(open_room.clone())));
                    open_list.show();
                }),
                IconButton(
                    Icon(Symbols::delete).size(Sp(24.0)),
                    move || {
                        pending.set(Some((clear_id.clone(), clear_name.clone())));
                        dialog.show();
                    },
                    IconButtonConfig::default(),
                )
                .semantics(
                    Semantics::new(Role::Button).with_label(l10n::text("media_cache_clear")),
                ),
            ));
        }
        body.push(breakdown_card(l10n::text("media_cache_by_chat"), rows));
    }

    body.push(HorizontalDivider(DividerConfig {
        color: theme().outline_variant,
        thickness: Dp(1.0),
        modifier: Modifier::new().padding_values(PaddingValues {
            top: Dp(16.0),
            ..PaddingValues::default()
        }),
    }));
    let keep = keep_days.get();
    let limit = cache_limit.get();
    let max = max_file.get();
    let save_policy: Rc<dyn Fn()> = {
        let save = policy_save.clone();
        let st = store.clone();
        let kd = keep_days.clone();
        let cl = cache_limit.clone();
        let mf = max_file.clone();
        Rc::new(move || {
            let (k, l, m) = (kd.get(), cl.get(), mf.get());
            save.start(&st, move |core| async move {
                core.set_media_retention_policy(
                    if k == 0 { None } else { Some(k) },
                    if l == 0 { None } else { Some(l * 1024 * 1024) },
                    if m == 0 { None } else { Some(m * 1024 * 1024) },
                )
                .await
            });
        })
    };
    let keep_label = if keep == 0 {
        l10n::text("media_cache_keep_forever")
    } else {
        l10n::text_with("media_cache_days", &[&keep.to_string()])
    };
    body.push(option_row(
        l10n::text("media_cache_keep_media"),
        keep_label,
        keep_options
            .iter()
            .map(|days| {
                if *days == 0 {
                    l10n::text("media_cache_keep_forever")
                } else {
                    l10n::text_with("media_cache_days", &[&days.to_string()])
                }
            })
            .collect(),
        "media:keep-menu".to_string(),
        policy_enabled,
        {
            let kd = keep_days.clone();
            let save = save_policy.clone();
            Rc::new(move |index| {
                if kd.get() == keep_options[index] {
                    return;
                }
                kd.set(keep_options[index]);
                save();
            })
        },
    ));
    let limit_label = if limit == 0 {
        l10n::text("media_cache_unlimited")
    } else {
        format::format_bytes(limit * 1024 * 1024)
    };
    body.push(option_row(
        l10n::text("media_cache_cache_limit"),
        limit_label,
        limit_options
            .iter()
            .map(|mb| {
                if *mb == 0 {
                    l10n::text("media_cache_unlimited")
                } else {
                    format::format_bytes(mb * 1024 * 1024)
                }
            })
            .collect(),
        "media:limit-menu".to_string(),
        policy_enabled,
        {
            let cl = cache_limit.clone();
            let save = save_policy.clone();
            Rc::new(move |index| {
                if cl.get() == limit_options[index] {
                    return;
                }
                cl.set(limit_options[index]);
                save();
            })
        },
    ));
    let max_label = if max == 0 {
        l10n::text("media_cache_unlimited")
    } else {
        format::format_bytes(max * 1024 * 1024)
    };
    body.push(option_row(
        l10n::text("media_cache_max_file"),
        max_label,
        file_options
            .iter()
            .map(|mb| {
                if *mb == 0 {
                    l10n::text("media_cache_unlimited")
                } else {
                    format::format_bytes(mb * 1024 * 1024)
                }
            })
            .collect(),
        "media:max-menu".to_string(),
        policy_enabled,
        {
            let mf = max_file.clone();
            let save = save_policy.clone();
            Rc::new(move |index| {
                if mf.get() == file_options[index] {
                    return;
                }
                mf.set(file_options[index]);
                save();
            })
        },
    ));

    body.push(HorizontalDivider(DividerConfig {
        color: theme().outline_variant,
        thickness: Dp(1.0),
        modifier: Modifier::new().padding_values(PaddingValues {
            top: Dp(8.0),
            ..PaddingValues::default()
        }),
    }));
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
    let older_button = DropdownMenu(
        older_menu.clone(),
        Modifier::new().fill_max_width(),
        OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let menu = older_menu.clone();
                move || menu.open()
            },
            ButtonConfig {
                enabled: !is_loading,
                ..Default::default()
            },
            || Text(l10n::text("media_cache_clear_older")),
        ),
        older_entries,
        DropdownMenuConfig::default(),
    );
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
    let above_button = DropdownMenu(
        above_menu.clone(),
        Modifier::new().fill_max_width(),
        OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let menu = above_menu.clone();
                move || menu.open()
            },
            ButtonConfig {
                enabled: !is_loading,
                ..Default::default()
            },
            || Text(l10n::text("media_cache_clear_above")),
        ),
        above_entries,
        DropdownMenuConfig::default(),
    );
    body.push(
        Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(16.0)))
                .gap(Dp(12.0)),
        )
        .child((
            older_button,
            above_button,
            Button(
                Modifier::new().fill_max_width(),
                {
                    let dialog = clear_all_state.clone();
                    move || dialog.show()
                },
                ButtonConfig {
                    enabled: !is_loading,
                    colors: Some(ButtonColors {
                        container_color: theme().error,
                        content_color: theme().on_error,
                        disabled_container_color: theme().error,
                        disabled_content_color: theme().on_error,
                    }),
                    ..Default::default()
                },
                || Text(l10n::text("media_cache_clear_media_cache")),
            ),
        )),
    );

    let clear_store = store.clone();
    let media_for_older = media.clone();
    let older = older_days.get();
    let now = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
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
        l10n::text_with("media_cache_clear_older_confirm", &[&older.to_string()]),
        l10n::text("media_cache_clear_confirm_body"),
        false,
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
        l10n::text_with(
            "media_cache_clear_above_title",
            &[&format::format_bytes(above)],
        ),
        l10n::text_with(
            "media_cache_clear_above_body",
            &[&format::format_bytes(above)],
        ),
        true,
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
        true,
        Rc::new(move || {
            let selected = selected_for_delete.get();
            let mut uris = Vec::new();
            for item in delete_store
                .media_items
                .get()
                .iter()
                .filter(|item| selected.contains(&item.uri))
            {
                uris.push(item.uri.clone());
                if let Some(thumb) = &item.thumbnail_uri {
                    uris.push(thumb.clone());
                }
            }
            clear_uris(&delete_store, uris);
            selected_for_delete.set(Vec::new());
        }),
    );

    let clear_type_dialog = confirm_dialog(
        clear_type_state.clone(),
        l10n::text_with(
            "media_cache_clear_type_title",
            &[&pending_type
                .get()
                .map(|kind| media_kind_label(&kind))
                .unwrap_or_default()],
        ),
        l10n::text("media_cache_clear_type_body"),
        true,
        {
            let st = store.clone();
            let pending = pending_type.clone();
            Rc::new(move || {
                if let Some(kind) = pending.get() {
                    let _ = st.commands.send(Command::ClearMediaType { kind });
                }
            })
        },
    );
    let clear_chat_dialog = confirm_dialog(
        clear_chat_state.clone(),
        l10n::text("media_cache_clear_chat_title"),
        l10n::text_with(
            "media_cache_clear_chat_body",
            &[&pending_chat.get().map(|(_, name)| name).unwrap_or_default()],
        ),
        true,
        {
            let st = store.clone();
            let pending = pending_chat.clone();
            Rc::new(move || {
                if let Some((room_id, _)) = pending.get() {
                    let _ = st.commands.send(Command::ClearMediaCache {
                        room_id: Some(room_id),
                    });
                }
            })
        },
    );
    let clear_all_dialog = confirm_dialog(
        clear_all_state.clone(),
        l10n::text("media_cache_clear_confirm_title"),
        l10n::text("media_cache_clear_confirm_body"),
        false,
        {
            let st = store.clone();
            Rc::new(move || {
                let _ = st.commands.send(Command::ClearMediaCache { room_id: None });
            })
        },
    );

    stacked(
        page(
            toolbar(&store, l10n::text("media_cache"), vec![]),
            scrolling(
                "media:cache",
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).with_children(body),
            ),
            None,
        ),
        ZStack(Modifier::new().fill_max_size()).child((
            older_dialog,
            above_dialog,
            clear_type_dialog,
            clear_chat_dialog,
            clear_all_dialog,
            media_list,
            delete_dialog,
        )),
    )
}
