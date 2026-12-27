use std::rc::Rc;

use chrono::{Datelike, Local, TimeZone};

use repose_core::prelude::*;
use repose_core::{FontWeight, ImageFit};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, Checkbox, CheckboxConfig, Surface, SurfaceConfig, TextButton,
};
use repose_ui::*;

use sages_core::RoomListEntry;

use crate::components::avatar::avatar;
use crate::components::core::{
    pad_hv, row_clickable, secondary_click, silent_unread_dot, unread_badge_count,
};
use crate::l10n;
use crate::store::Store;
use crate::symbols::Symbols;
use crate::theme;

pub fn format_relative_time(timestamp_ms: i64, use_24_hour: bool) -> String {
    let now = crate::components::format::local_now();
    let Some(message_time) = crate::components::format::local_from_epoch_ms(timestamp_ms) else {
        return String::new();
    };
    let delta = now.signed_duration_since(message_time);
    let minutes = delta.num_minutes();
    let hours = delta.num_hours();

    if minutes < 1 {
        return "now".to_string();
    }
    if hours < 1 {
        return format!("{minutes}m");
    }
    if now.date_naive() == message_time.date_naive() {
        return crate::components::format::format_time(timestamp_ms.max(0) as u64, use_24_hour);
    }
    if (now.date_naive() - message_time.date_naive()).num_days() == 1 {
        return l10n::text("yesterday");
    }
    if delta.num_days() < 7 {
        return message_time.format("%a").to_string();
    }
    if now.year() == message_time.year() {
        return message_time.format("%-d %b").to_string();
    }
    message_time.format("%-d/%-m/%y").to_string()
}

pub fn format_sender_name(sender: &str) -> String {
    let Some(stripped) = sender.strip_prefix('@') else {
        return sender.to_string();
    };
    let local = stripped.split(':').next().unwrap_or(stripped);
    local.chars().take(15).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LastMessageKind {
    Text,
    Image,
    Video,
    Audio,
    File,
    Sticker,
    Location,
    Poll,
    Call,
    Encrypted,
    Redacted,
    Membership,
    Unknown,
}

pub fn determine_message_type(entry: &RoomListEntry) -> LastMessageKind {
    let Some(latest) = entry.latest_event.as_ref() else {
        return LastMessageKind::Unknown;
    };
    if latest.is_redacted {
        return LastMessageKind::Redacted;
    }
    let msgtype = latest.msgtype.as_deref();
    let event_type = latest.event_type.as_str();
    match msgtype {
        Some("m.image") => return LastMessageKind::Image,
        Some("m.video") => return LastMessageKind::Video,
        Some("m.audio") => return LastMessageKind::Audio,
        Some("m.file") => return LastMessageKind::File,
        Some("m.sticker") => return LastMessageKind::Sticker,
        Some("m.location") => return LastMessageKind::Location,
        _ => {}
    }
    match event_type {
        "m.poll.start" => LastMessageKind::Poll,
        "m.call.invite" | "m.rtc.notification" | "m.call.notify" => LastMessageKind::Call,
        "m.room.member"
        | "m.room.create"
        | "m.room.name"
        | "m.room.topic"
        | "m.room.avatar"
        | "m.room.canonical_alias"
        | "m.room.encryption"
        | "m.room.guest_access"
        | "m.room.history_visibility"
        | "m.room.join_rules"
        | "m.room.power_levels"
        | "m.room.server_acl"
        | "m.room.third_party_invite"
        | "m.room.pinned_events"
        | "m.space.child"
        | "m.space.parent"
        | "m.policy.rule.room"
        | "m.policy.rule.server"
        | "m.policy.rule.user" => LastMessageKind::Membership,
        _ => {
            if latest.is_encrypted && latest.body.is_none() {
                LastMessageKind::Encrypted
            } else {
                LastMessageKind::Text
            }
        }
    }
}

pub struct RoomPreview {
    pub text: String,
    pub icon: Option<repose_material::Symbol>,
}

pub fn latest_preview(entry: &RoomListEntry) -> RoomPreview {
    let kind = determine_message_type(entry);
    let sender = entry
        .latest_event
        .as_ref()
        .map(|e| {
            e.sender_display_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| e.sender.clone())
        })
        .filter(|_| !entry.is_dm);
    let prefix = sender
        .map(|s| format!("{}: ", format_sender_name(&s)))
        .unwrap_or_default();
    let raw_body = entry.latest_event.as_ref().and_then(|e| {
        if kind == LastMessageKind::Call {
            return e.body.clone();
        }
        e.body.as_deref().and_then(|b| {
            if b.starts_with("mxc://") {
                None
            } else if e.msgtype.as_deref() == Some("m.emote") {
                Some(format!("* {b}"))
            } else {
                Some(b.to_string())
            }
        })
    });
    let with_prefix = |body: String| -> String { format!("{prefix}{body}") };
    let trim = |v: String| -> String {
        v.chars()
            .take(theme::limits::PREVIEW_CHARS_MEDIUM)
            .collect::<String>()
            .replace('\n', " ")
    };
    match kind {
        LastMessageKind::Text => RoomPreview {
            text: with_prefix(
                raw_body
                    .map(trim)
                    .unwrap_or_else(|| l10n::text("no_messages_yet")),
            ),
            icon: None,
        },
        LastMessageKind::Image => RoomPreview {
            text: with_prefix(l10n::text("photo")),
            icon: raw_body.is_none().then_some(Symbols::image),
        },
        LastMessageKind::Video => RoomPreview {
            text: with_prefix(l10n::text("video")),
            icon: Some(Symbols::videocam),
        },
        LastMessageKind::Audio => RoomPreview {
            text: with_prefix(l10n::text("audio_message")),
            icon: Some(Symbols::mic),
        },
        LastMessageKind::File => RoomPreview {
            text: with_prefix(raw_body.map(trim).unwrap_or_else(|| l10n::text("file"))),
            icon: Some(Symbols::attach_file),
        },
        LastMessageKind::Sticker => RoomPreview {
            text: with_prefix(l10n::text("picker_sticker")),
            icon: Some(Symbols::sentiment_satisfied),
        },
        LastMessageKind::Location => RoomPreview {
            text: with_prefix(l10n::text("location")),
            icon: Some(Symbols::place),
        },
        LastMessageKind::Poll => RoomPreview {
            text: with_prefix(l10n::text("picker_poll")),
            icon: Some(Symbols::bar_chart),
        },
        LastMessageKind::Call => RoomPreview {
            text: with_prefix(l10n::text("call")),
            icon: Some(Symbols::call),
        },
        LastMessageKind::Encrypted => RoomPreview {
            text: l10n::text("encrypted_message"),
            icon: Some(Symbols::lock_filled),
        },
        LastMessageKind::Redacted => RoomPreview {
            text: with_prefix(l10n::text("message_deleted")),
            icon: None,
        },
        LastMessageKind::Membership => RoomPreview {
            text: raw_body
                .map(trim)
                .unwrap_or_else(|| l10n::text("membership_changed")),
            icon: None,
        },
        LastMessageKind::Unknown => RoomPreview {
            text: raw_body
                .map(trim)
                .unwrap_or_else(|| l10n::text("encrypted_or_unknown_message")),
            icon: None,
        },
    }
}

pub fn unread_marker_count(entry: &RoomListEntry) -> u64 {
    if entry.marked_unread {
        entry.messages.max(1)
    } else {
        entry.messages
    }
}

fn allows_media_previews(mode: crate::settings::MediaPreviewsMode, is_dm: bool) -> bool {
    match mode {
        crate::settings::MediaPreviewsMode::On => true,
        crate::settings::MediaPreviewsMode::Private => is_dm,
        crate::settings::MediaPreviewsMode::Off => false,
    }
}

const PREVIEW_PX: u32 = 48;

fn request_preview(store: &Store, mxc: &str) -> Option<repose_core::ImageHandle> {
    let key = format!("{mxc}@{PREVIEW_PX}");
    if let Some(handle) = store.image_handle(&key) {
        return Some(handle);
    }
    store.request_image(mxc, PREVIEW_PX);
    None
}

/// mxc ref + image fit for the preview thumbnail of media messages, if any.
fn preview_thumbnail(
    store: &std::rc::Rc<Store>,
    entry: &RoomListEntry,
    media_previews: crate::settings::MediaPreviewsMode,
) -> Option<(repose_core::ImageHandle, ImageFit)> {
    if !allows_media_previews(media_previews, entry.is_dm) {
        return None;
    }
    let latest = entry.latest_event.as_ref()?;
    match determine_message_type(entry) {
        LastMessageKind::Image => {
            let att = latest.attachment.as_ref()?;
            let (mxc, encrypted) = match (&att.thumbnail_mxc_uri, att.thumbnail_encrypted.is_some())
            {
                (Some(thumb), true) => return None,
                (Some(thumb), false) => (thumb, false),
                (None, _) => (&att.mxc_uri, att.encrypted.is_some()),
            };
            if encrypted {
                return None;
            }
            request_preview(store, mxc).map(|h| (h, ImageFit::Cover))
        }
        LastMessageKind::Sticker => {
            let st = latest.sticker.as_ref()?;
            let (mxc, encrypted) = match (&st.thumbnail_mxc_uri, st.thumbnail_encrypted.is_some()) {
                (Some(thumb), true) => return None,
                (Some(thumb), false) => (thumb, false),
                (None, _) => (&st.mxc_uri, st.encrypted.is_some()),
            };
            if encrypted {
                return None;
            }
            request_preview(store, mxc).map(|h| (h, ImageFit::Contain))
        }
        _ => None,
    }
}

fn hero_stack(store: &Store, heroes: &[sages_core::RoomHeroInfo]) -> View {
    let th = theme();
    let shown: Vec<&sages_core::RoomHeroInfo> = heroes.iter().take(4).collect();
    let step = 17.0f32;
    let overflow = heroes.len() > shown.len();
    let extra = if overflow { 1usize } else { 0 };
    let width = Dp(step * (shown.len().saturating_sub(1) + extra) as f32 + 44.0);
    ZStack(Modifier::new().width(width).height(Dp(52.0))).with_children({
        let mut children: Vec<View> = Vec::with_capacity(shown.len() + 1);
        for (index, hero) in shown.iter().enumerate() {
            let real_index = shown.len() - 1 - index;
            let x = step * real_index as f32;
            children.push(
                Box(Modifier::new()
                    .absolute()
                    .inset(Some(Dp(x)), Some(Dp(4.0)), None, None))
                .child(
                    Box(Modifier::new()
                        .size(Dp(44.0), Dp(44.0))
                        .background(th.surface_container)
                        .clip_rounded(Dp(22.0)))
                    .child(avatar(
                        store,
                        hero.display_name.as_deref().unwrap_or(&hero.user_id),
                        hero.avatar_url.as_deref(),
                        Dp(40.0),
                        th.primary_container,
                        th.on_primary_container,
                    )),
                ),
            );
        }
        if overflow {
            let x = step * shown.len() as f32;
            children.push(
                Box(Modifier::new()
                    .absolute()
                    .inset(Some(Dp(x)), Some(Dp(4.0)), None, None))
                .child(
                    Box(Modifier::new()
                        .size(Dp(44.0), Dp(44.0))
                        .background(th.surface_variant)
                        .clip_rounded(Dp(22.0))
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER))
                    .child(
                        Text(format!("+{}", heroes.len() - shown.len()))
                            .type_style(th.typography.label_small)
                            .color(th.on_surface_variant),
                    ),
                ),
            );
        }
        children
    })
}

pub fn room_list_item(
    store: &std::rc::Rc<Store>,
    entry: &RoomListEntry,
    on_click: Rc<dyn Fn()>,
    on_long_click: Option<Rc<dyn Fn()>>,
    selection_mode: bool,
    selected: bool,
    draft: Option<String>,
) -> View {
    let th = theme();
    let settings = store.settings.get();
    let has_unread = entry.messages > 0 || entry.marked_unread;
    let unread = entry.notifications;
    let show_count = settings.show_silent_unread_count;
    let parent_spaces = if settings.show_space_badge_in_room_list {
        store
            .parent_spaces
            .get()
            .get(&entry.room_id)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let heroes: Vec<sages_core::RoomHeroInfo> = if settings.show_room_list_heroes && !entry.is_dm {
        store
            .room_heroes
            .get()
            .get(&entry.room_id)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let avatar_badge: Option<View> = if show_count && unread > 0 {
        Some(unread_badge_count(unread))
    } else if has_unread || unread > 0 {
        Some(silent_unread_dot())
    } else {
        None
    };
    let base = if !heroes.is_empty() {
        hero_stack(store, &heroes)
    } else {
        avatar(
            store,
            &entry.name,
            entry.avatar_url.as_deref(),
            Dp(52.0),
            th.primary_container,
            th.on_primary_container,
        )
    };
    let base_width = if !heroes.is_empty() {
        let shown = heroes.len().min(4);
        let extra = if heroes.len() > shown { 1usize } else { 0 };
        17.0 * (shown.saturating_sub(1) + extra) as f32 + 44.0
    } else {
        52.0
    };
    let mut avatar_children: Vec<View> = vec![base];
    if let Some(badge) = avatar_badge {
        avatar_children.push(
            Box(Modifier::new()
                .absolute()
                .inset(None, Some(Dp(-4.0)), Some(Dp(-4.0)), None))
            .child(badge),
        );
    }
    if !parent_spaces.is_empty() {
        avatar_children.push(
            Box(Modifier::new()
                .absolute()
                .inset(None, None, Some(Dp(-2.0)), Some(Dp(-2.0))))
            .child(
                Box(Modifier::new()
                    .size(Dp(18.0), Dp(18.0))
                    .background(th.surface_container)
                    .clip_rounded(Dp(9.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(
                    Icon(Symbols::workspaces)
                        .size(Sp(11.0))
                        .color(th.on_surface_variant),
                ),
            ),
        );
    }
    let avatar_or_heroes = ZStack(
        Modifier::new()
            .size(Dp(base_width), Dp(52.0))
            .flex_shrink(0.0),
    )
    .with_children(avatar_children);

    let leading = if selection_mode {
        Row(Modifier::new()
            .gap(theme::spacing::SM)
            .align_items(AlignItems::CENTER))
        .child((
            Checkbox(
                selected,
                |_| {},
                CheckboxConfig {
                    enabled: true,
                    ..Default::default()
                },
            ),
            avatar_or_heroes,
        ))
    } else {
        avatar_or_heroes
    };

    let name = Text(entry.name.clone())
        .type_style(th.typography.body_large)
        .font_weight(if has_unread {
            FontWeight::BOLD
        } else {
            FontWeight::MEDIUM
        })
        .max_lines(1)
        .overflow_ellipsize()
        .modifier(Modifier::new().weight_with_fill(1.0, false));

    let mut name_row: Vec<View> = vec![name];
    if entry.is_favourite {
        name_row.push(Box(Modifier::new().width(Dp(4.0))));
        name_row.push(Icon(Symbols::star_filled).size(Sp(14.0)).color(th.primary));
    }
    if entry.is_encrypted {
        name_row.push(Box(Modifier::new().width(Dp(4.0))));
        name_row.push(Icon(Symbols::lock_filled).size(Sp(14.0)).color(th.tertiary));
    }
    if store
        .live_sharing_rooms
        .get()
        .iter()
        .any(|room| room == &entry.room_id)
    {
        name_row.push(Box(Modifier::new().width(Dp(4.0))));
        name_row.push(
            Icon(Symbols::my_location_filled)
                .size(Sp(14.0))
                .color(th.error),
        );
    }
    if entry.is_dm {
        let status_line = [
            entry
                .peer_status_emoji
                .as_deref()
                .filter(|s| !s.trim().is_empty()),
            entry
                .peer_status_text
                .as_deref()
                .filter(|s| !s.trim().is_empty()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
        if !status_line.is_empty() {
            name_row.push(Box(Modifier::new().width(Dp(4.0))));
            name_row.push(Surface(
                SurfaceConfig {
                    color: th.surface_variant,
                    shape_radius: th.shapes.extra_small,
                    ..Default::default()
                },
                move || {
                    Text(status_line)
                        .type_style(th.typography.label_small)
                        .color(th.on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize()
                        .modifier(
                            Modifier::new()
                                .max_width(Dp(140.0))
                                .padding_values(pad_hv(Dp(6.0), Dp(2.0))),
                        )
                },
            ));
        }
        if entry.peer_call_joined_ts_ms.is_some() {
            name_row.push(Box(Modifier::new().width(Dp(4.0))));
            name_row.push(Icon(Symbols::call).size(Sp(14.0)).color(th.primary));
        }
    }
    if !parent_spaces.is_empty() {
        if let Some(first) = parent_spaces.first() {
            name_row.push(Box(Modifier::new().width(theme::spacing::SM)));
            name_row.push(
                Box(Modifier::new()
                    .size(Dp(18.0), Dp(18.0))
                    .border(Dp(1.0), th.surface_container, Dp(9.0))
                    .clip_rounded(Dp(9.0)))
                .child(avatar(
                    store,
                    first.name.as_deref().unwrap_or(&first.space_id),
                    first.avatar_url.as_deref(),
                    Dp(16.0),
                    th.primary_container,
                    th.on_primary_container,
                )),
            );
            if parent_spaces.len() > 1 {
                name_row.push(Box(Modifier::new().width(Dp(2.0))));
                name_row.push(
                    Text(format!("+{}", parent_spaces.len() - 1))
                        .type_style(th.typography.label_small)
                        .color(th.on_surface_variant),
                );
            }
        }
    }
    let name_row = Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(name_row);

    let preview = latest_preview(entry);
    let preview_line: View = if let Some(draft) = draft {
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(Dp(4.0))
            .min_width(Dp(0.0)))
        .child((
            Text(l10n::text("draft_prefix"))
                .type_style(th.typography.body_medium)
                .color(th.tertiary)
                .font_weight(FontWeight::MEDIUM),
            Text(draft)
                .type_style(th.typography.body_medium)
                .color(th.tertiary)
                .max_lines(1)
                .overflow_ellipsize()
                .modifier(Modifier::new().weight(1.0)),
        ))
    } else {
        let mut children: Vec<View> = Vec::new();
        let thumbnail = preview_thumbnail(store, entry, settings.media_previews);
        if let Some((handle, fit)) = thumbnail {
            children.push(
                Image(
                    Modifier::new()
                        .size(Dp(20.0), Dp(20.0))
                        .clip_rounded(Dp(4.0)),
                    handle,
                )
                .image_fit(fit),
            );
        } else if let Some(icon) = preview.icon {
            children.push(Icon(icon).size(Sp(14.0)).color(th.on_surface_variant));
        }
        children.push(
            Text(preview.text)
                .type_style(th.typography.body_medium)
                .color(if has_unread {
                    th.on_surface
                } else {
                    th.on_surface_variant
                })
                .font_weight(if has_unread {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .max_lines(1)
                .overflow_ellipsize()
                .modifier(Modifier::new().weight(1.0)),
        );
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(Dp(4.0))
            .min_width(Dp(0.0)))
        .with_children(children)
    };

    let time_str = entry
        .latest_event
        .as_ref()
        .map(|e| format_relative_time(e.timestamp, settings.use_24_hour_time))
        .unwrap_or_default();

    let mut trailing: Vec<View> = Vec::new();
    if !time_str.is_empty() {
        trailing.push(
            Text(time_str)
                .type_style(th.typography.label_small)
                .color(if has_unread {
                    th.primary
                } else {
                    th.on_surface_variant
                }),
        );
    }

    let row_content = Row(Modifier::new()
        .fill_max_width()
        .padding_values(pad_hv(theme::spacing::LG, theme::spacing::MD))
        .align_items(AlignItems::CENTER))
    .child((
        leading,
        Box(Modifier::new().width(theme::spacing::MD)),
        Column(Modifier::new().weight(1.0).min_width(Dp::ZERO).gap(Dp(2.0)))
            .child((name_row, preview_line)),
        Box(Modifier::new().width(theme::spacing::SM)),
        Row(Modifier::new()
            .align_items(AlignItems::CENTER)
            .gap(theme::spacing::SM))
        .with_children(trailing),
    ));

    let (background, content_color) = if selected {
        (th.secondary_container, th.on_secondary_container)
    } else {
        (th.surface_container, th.on_surface)
    };
    let modifier = row_clickable(content_color)
        .fill_max_width()
        .on_click(move || on_click());
    let modifier = match on_long_click {
        Some(long_click) => {
            let press = long_click.clone();
            secondary_click(modifier.on_long_click(move || press()), long_click)
        }
        None => modifier,
    };
    let row = Surface(
        SurfaceConfig {
            color: background,
            content_color: Some(content_color),
            shape_radius: Dp(0.0),
            modifier,
            ..Default::default()
        },
        move || row_content,
    );
    if selection_mode {
        return row;
    }
    let unread = entry.messages > 0 || entry.marked_unread || entry.notifications > 0;
    let action = Rc::new({
        let store = store.clone();
        let room = entry.room_id.clone();
        move |swipe: crate::settings::RoomSwipeAction| {
            use crate::settings::RoomSwipeAction;
            match swipe {
                RoomSwipeAction::MarkRead => store.mark_room_read(&room),
                RoomSwipeAction::MarkUnread => store.mark_room_unread(&room),
                RoomSwipeAction::ToggleUnread => {
                    if unread {
                        store.mark_room_read(&room);
                    } else {
                        store.mark_room_unread(&room);
                    }
                }
                RoomSwipeAction::Nothing => {}
            }
        }
    });
    crate::components::core::swipe_action_row(
        &format!("room-swipe:{}", entry.room_id),
        settings.swipe_right_action,
        settings.swipe_left_action,
        action,
        row,
    )
}

pub fn invite_list_item(store: &Store, entry: &RoomListEntry, on_open: Rc<dyn Fn()>) -> View {
    let th = theme();
    let avatar_view = avatar(
        store,
        &entry.name,
        entry.avatar_url.as_deref(),
        Dp(52.0),
        th.primary_container,
        th.on_primary_container,
    );
    Surface(
        SurfaceConfig {
            color: th.surface_container,
            tonal_elevation: Dp(3.0),
            modifier: Modifier::new()
                .fill_max_width()
                .clickable()
                .on_click(move || on_open()),
            ..Default::default()
        },
        move || {
            let invite_row = Row(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(theme::spacing::LG, theme::spacing::MD))
                .gap(theme::spacing::MD)
                .align_items(AlignItems::CENTER))
            .child((
                avatar_view,
                Column(Modifier::new().flex_grow(1.0).min_width(Dp(0.0))).with_children({
                    let mut col = vec![
                        Text(entry.name.clone())
                            .type_style(th.typography.body_large)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .max_lines(1)
                            .overflow_ellipsize(),
                        Box(Modifier::new().height(Dp(2.0))),
                        Text(l10n::text("invited_you_to_join"))
                            .type_style(th.typography.body_medium)
                            .color(th.on_surface_variant),
                    ];
                    if let Some(topic) = entry.topic.clone().filter(|t| !t.trim().is_empty()) {
                        col.push(
                            Text(topic)
                                .type_style(th.typography.body_small)
                                .color(th.on_surface_variant)
                                .max_lines(1)
                                .overflow_ellipsize(),
                        );
                    }
                    col
                }),
                Icon(Symbols::chevron_right)
                    .size(Sp(24.0))
                    .color(th.on_surface_variant),
            ));
            invite_row
        },
    )
}
