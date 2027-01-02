use std::cell::{Cell, RefCell};
use std::rc::Rc;
use web_time::{Duration, Instant};

use repose_core::FontWeight;
use repose_core::TextAlign;
use repose_core::animation::{AnimationSpec, CubicBezier};
use repose_core::dnd::{DragDropModifierExt, DroppedFiles};
use repose_core::prelude::*;
use repose_material::material3::{
    CircularProgressIndicator, CircularWavyProgressIndicator, CircularWavyProgressIndicatorConfig,
    ExtendedFAB, FABConfig, IconButton, IconButtonConfig, OutlinedButton, SmallFAB, TopAppBar,
    TopAppBarConfig,
};
use repose_ui::anim::animate_f32;
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::lazy::MeasuredLazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::*;

use sages_core::{AttachmentKind, EventType, MessageEvent};

use crate::components::message_bubble::{BubbleArgs, message_bubble, sticker_message};
use crate::components::message_sheets::{
    RoomMemberTarget, message_action_sheet, message_info_sheet, read_receipts_sheet,
    report_content_dialog, room_member_sheet, seen_by_chip,
};
use crate::components::sheets::{scroll_sheet_content, sync_sheet_request};
use crate::store::{Command, Store};
use crate::{
    components::{
        avatar::avatar,
        core::{day_divider, icon_button, ripple_clickable, secondary_click, unread_divider},
        format,
    },
    l10n,
    store::Route,
    symbols::Symbols,
};
use repose_material::Icon;

#[derive(Clone, PartialEq)]
struct TimelineCacheKey {
    source_ptr: usize,
    me: Option<String>,
    last_read: Option<sages_core::OwnReceipt>,
    hide_deleted_bits: u64,
    visibility_bits: u64,
    room_retention: Option<u64>,
    is_dm: bool,
    is_public: bool,
    link_previews: crate::settings::LinkPreviewsMode,
    room_encrypted: bool,
    minute: u64,
}

fn visibility_settings_bits(settings: &crate::settings::Settings) -> u64 {
    use crate::settings::HideInRoomsMode;
    let encode = |mode: HideInRoomsMode| -> u64 {
        match mode {
            HideInRoomsMode::Never => 0,
            HideInRoomsMode::PublicRooms => 1,
            HideInRoomsMode::NonDMs => 2,
            HideInRoomsMode::Always => 3,
        }
    };
    [
        settings.compact_public_room_redacted_events,
        settings.compact_public_room_membership_events,
        settings.compact_public_room_profile_change_events,
        settings.compact_public_room_topic_events,
        settings.compact_public_room_room_name_events,
        settings.compact_public_room_room_avatar_events,
        settings.compact_public_room_room_encryption_events,
        settings.compact_public_room_room_pinned_events,
        settings.compact_public_room_room_power_levels_events,
        settings.compact_public_room_room_canonical_alias_events,
        settings.compact_public_room_join_rules_events,
        settings.compact_public_room_history_visibility_events,
        settings.compact_public_room_guest_access_events,
        settings.compact_public_room_server_acl_events,
        settings.compact_public_room_tombstone_events,
        settings.compact_public_room_space_child_events,
        settings.compact_public_room_other_state_events,
    ]
    .into_iter()
    .enumerate()
    .fold(0u64, |bits, (index, mode)| {
        bits | (encode(mode) << (index * 2))
    })
}

struct TimelineDerived {
    messages: Rc<Vec<Rc<MessageEvent>>>,
    plain: Rc<Vec<MessageEvent>>,
    chronological: Rc<Vec<MessageEvent>>,
    grouping: Rc<Vec<(bool, bool, bool, bool)>>,
    unread: Option<usize>,
    boundary_loaded: bool,
    sender_profiles: Rc<std::collections::HashMap<String, (Option<String>, Option<String>)>>,
    item_ids: Rc<Vec<String>>,
    next_retention_expiry: Option<u64>,
}

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn is_unread_candidate(m: &MessageEvent, me: Option<&str>) -> bool {
    me != Some(m.sender.as_str())
        && !m.event_id.trim().is_empty()
        && matches!(m.send_state, None | Some(sages_core::SendState::Sent))
        && matches!(
            m.event_type,
            EventType::Message
                | EventType::Emote
                | EventType::Poll
                | EventType::Sticker
                | EventType::Location
                | EventType::LiveLocation
        )
}

fn first_unread(
    all: &[MessageEvent],
    visible: &[MessageEvent],
    marker: Option<&sages_core::OwnReceipt>,
    me: Option<&str>,
) -> (Option<usize>, bool) {
    let Some(marker) = marker else {
        return (None, false);
    };
    let boundary = marker
        .event_id
        .as_ref()
        .and_then(|id| all.iter().rposition(|m| &m.event_id == id));
    let after = boundary.map(|i| {
        all[i + 1..]
            .iter()
            .map(|m| m.event_id.as_str())
            .collect::<std::collections::HashSet<_>>()
    });
    let index = visible.iter().position(|m| {
        is_unread_candidate(m, me)
            && match &after {
                Some(ids) => ids.contains(m.event_id.as_str()),
                None => marker.ts_ms.is_some_and(|ts| m.timestamp_ms > ts),
            }
    });
    (index.map(|i| visible.len() - 1 - i), boundary.is_some())
}

const NEAR_BOTTOM_ROWS: usize = 3;

pub(super) fn show_jump_button(
    info: &repose_ui::lazy_states::LazyListLayoutInfo,
    start: usize,
) -> bool {
    info.visible_items
        .first()
        .is_some_and(|item| item.index > start + NEAR_BOTTOM_ROWS)
}

pub(super) fn near_bottom(info: &repose_ui::lazy_states::LazyListLayoutInfo, start: usize) -> bool {
    info.visible_items.first().is_none_or(|item| {
        if item.index == start {
            item.offset_px >= -Dp(8.0).to_px().0.round()
        } else {
            item.index <= start + NEAR_BOTTOM_ROWS
        }
    })
}

fn is_system_like(m: &MessageEvent) -> bool {
    matches!(
        m.event_type,
        EventType::MembershipChange
            | EventType::ProfileChange
            | EventType::RoomName
            | EventType::RoomTopic
            | EventType::RoomAvatar
            | EventType::RoomEncryption
            | EventType::RoomPinnedEvents
            | EventType::RoomPowerLevels
            | EventType::RoomCanonicalAlias
            | EventType::OtherState
            | EventType::CallInvite
            | EventType::CallNotification
            | EventType::Unsupported
    ) && !m.body.trim().is_empty()
}

fn system_visibility_key(m: &MessageEvent) -> Option<&'static str> {
    if m.is_redacted {
        return Some("redacted");
    }
    Some(match m.event_type {
        EventType::MembershipChange => "membership",
        EventType::ProfileChange => "profile",
        EventType::RoomName => "room_name",
        EventType::RoomTopic => "room_topic",
        EventType::RoomAvatar => "room_avatar",
        EventType::RoomEncryption => "room_encryption",
        EventType::RoomPinnedEvents => "room_pinned",
        EventType::RoomPowerLevels => "power_levels",
        EventType::RoomCanonicalAlias => "canonical_alias",
        EventType::OtherState => match m.state_event_type.as_deref() {
            Some("m.room.join_rules") => "join_rules",
            Some("m.room.history_visibility") => "history_visibility",
            Some("m.room.guest_access") => "guest_access",
            Some("m.room.server_acl") => "server_acl",
            Some("m.room.tombstone") => "tombstone",
            Some("m.space.child") => "space_child",
            _ => "other_state",
        },
        _ => return None,
    })
}

fn hidden_by_system_visibility(
    m: &MessageEvent,
    settings: &crate::settings::Settings,
    is_dm: bool,
    is_public: bool,
) -> bool {
    let Some(key) = system_visibility_key(m) else {
        return false;
    };
    use crate::settings::HideInRoomsMode;
    let mode = match key {
        "redacted" => settings.compact_public_room_redacted_events,
        "membership" => settings.compact_public_room_membership_events,
        "profile" => settings.compact_public_room_profile_change_events,
        "room_topic" => settings.compact_public_room_topic_events,
        "room_name" => settings.compact_public_room_room_name_events,
        "room_avatar" => settings.compact_public_room_room_avatar_events,
        "room_encryption" => settings.compact_public_room_room_encryption_events,
        "room_pinned" => settings.compact_public_room_room_pinned_events,
        "power_levels" => settings.compact_public_room_room_power_levels_events,
        "canonical_alias" => settings.compact_public_room_room_canonical_alias_events,
        "join_rules" => settings.compact_public_room_join_rules_events,
        "history_visibility" => settings.compact_public_room_history_visibility_events,
        "guest_access" => settings.compact_public_room_guest_access_events,
        "server_acl" => settings.compact_public_room_server_acl_events,
        "tombstone" => settings.compact_public_room_tombstone_events,
        "space_child" => settings.compact_public_room_space_child_events,
        _ => settings.compact_public_room_other_state_events,
    };
    visibility_mode_matches(mode, is_dm, is_public)
}

fn visibility_mode_matches(
    mode: crate::settings::HideInRoomsMode,
    is_dm: bool,
    is_public: bool,
) -> bool {
    use crate::settings::HideInRoomsMode;
    match mode {
        HideInRoomsMode::Never => false,
        HideInRoomsMode::PublicRooms => is_public,
        HideInRoomsMode::NonDMs => !is_dm,
        HideInRoomsMode::Always => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::HideInRoomsMode as Mode;

    #[test]
    fn live_location_banner_label_uses_plural_form() {
        let single = live_location_label(1, "Alice");
        assert!(single.contains("Alice"));
        let many = live_location_label(3, "Alice");
        assert!(many.contains('3'));
    }

    #[test]
    fn system_event_visibility_matches_compose_rules() {
        assert!(!visibility_mode_matches(Mode::Never, false, true));
        assert!(visibility_mode_matches(Mode::PublicRooms, false, true));
        assert!(!visibility_mode_matches(Mode::PublicRooms, false, false));
        assert!(visibility_mode_matches(Mode::NonDMs, false, false));
        assert!(!visibility_mode_matches(Mode::NonDMs, true, false));
        assert!(visibility_mode_matches(Mode::Always, true, true));
    }
}

fn sender_label(m: &MessageEvent) -> String {
    m.sender_display_name
        .clone()
        .unwrap_or_else(|| m.sender.clone())
}

fn system_row(store: &Store, m: &MessageEvent) -> View {
    let th = theme();
    let content: View = if m.event_type == EventType::CallNotification {
        let video = m.call_type.as_deref() == Some("video");
        let audio = m.call_type.as_deref() == Some("audio");
        let icon = if m.call_declined && video {
            Symbols::videocam_off
        } else if m.call_declined {
            Symbols::call_missed
        } else if video {
            Symbols::videocam
        } else {
            Symbols::call
        };
        let tint = if m.call_declined {
            th.error
        } else {
            th.on_surface_variant
        };
        let text = if m.call_declined && video {
            l10n::text("video_call_declined")
        } else if m.call_declined && audio {
            l10n::text("voice_call_declined")
        } else if m.call_declined {
            l10n::text("call_declined")
        } else if video {
            l10n::text("video_call")
        } else if audio {
            l10n::text("voice_call")
        } else {
            m.body.trim().to_owned()
        };
        let time = format::format_time(m.timestamp_ms, store.settings.get().use_24_hour_time);
        Row(Modifier::new()
            .gap(Dp(12.0))
            .align_items(AlignItems::CENTER))
        .child((
            Icon(icon).size(Sp(16.0)).color(tint),
            Text(text)
                .type_style(th.typography.body_medium)
                .color(th.on_surface_variant),
            Text(time)
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant),
        ))
    } else {
        let text = if m.is_redacted {
            l10n::text("message_deleted")
        } else {
            m.body.trim().to_owned()
        };
        Text(text)
            .type_style(th.typography.body_medium)
            .color(th.colors.on_surface_variant)
            .text_align(TextAlign::Center)
    };
    Center(
        Modifier::new()
            .fill_max_width()
            .padding_values(repose_core::PaddingValues {
                left: crate::theme::spacing::MD,
                right: crate::theme::spacing::MD,
                top: crate::theme::spacing::XS,
                bottom: crate::theme::spacing::XS,
            }),
    )
    .child(
        Box(Modifier::new()
            .min_width(Dp(80.0))
            .max_width(Dp(320.0))
            .clip_rounded(Dp(8.0))
            .padding_values(repose_core::PaddingValues {
                left: Dp(8.0),
                right: Dp(8.0),
                top: Dp(2.0),
                bottom: Dp(2.0),
            }))
        .child(content),
    )
}

pub(super) enum MessageTimeline {
    Room {
        jump: Rc<dyn Fn(String)>,
        highlighted: Option<String>,
    },
    Thread {
        jump: Rc<dyn Fn(String)>,
        focused: Option<String>,
    },
}

pub(super) fn message_row(
    store: Rc<Store>,
    m: &MessageEvent,
    is_mine: bool,
    grouped_prev: bool,
    grouped_next: bool,
    is_dm: bool,
    timeline: MessageTimeline,
) -> View {
    if is_system_like(m) {
        return system_row(&store, m);
    }
    let event_id = m.event_id.clone();
    let room_id = m.room_id.clone();
    let (on_reply_jump, highlighted, in_thread) = match timeline {
        MessageTimeline::Room { jump, highlighted } => (jump, highlighted, false),
        MessageTimeline::Thread { jump, focused } => (jump, focused, true),
    };

    let open_store = store.clone();
    let attachment = m.attachment.clone();
    let has_sticker = m.sticker.is_some();
    let open_item_id = m.item_id.clone();
    let on_open_attachment: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(att) = attachment.clone() {
            if att.kind == sages_core::AttachmentKind::Image {
                open_store.viewer_event_id.set(Some(open_item_id.clone()));
            } else {
                let _ = open_store.commands.send(Command::DownloadAttachment {
                    key: att.mxc_uri.clone(),
                    destination: crate::store::AttachmentDownload::open(&att),
                    attachment: att,
                });
            }
        } else if has_sticker {
            open_store.viewer_event_id.set(Some(open_item_id.clone()));
        }
    });

    let long_store = store.clone();
    let long_event = m.clone();
    let on_long_press: Rc<dyn Fn()> = Rc::new(move || {
        long_store.message_actions.set(Some(long_event.clone()));
    });

    let settings = store.settings.get();
    let permissions = store.chat_permissions.get();
    let can_pin = permissions.as_ref().is_some_and(|permissions| {
        permissions.pin.presentation == sages_core::ActionPresentation::Enabled
    });
    let can_react = store
        .protocol_capabilities()
        .is_none_or(|caps| caps.reactions)
        && permissions.as_ref().is_none_or(|permissions| {
            permissions.send_reaction.presentation == sages_core::ActionPresentation::Enabled
        });
    let pinned = store.pinned_ids.get().iter().any(|id| id == &event_id);
    let copy: Rc<dyn Fn()> = {
        let body = m.body.clone();
        Rc::new(move || {
            let _ = crate::platform::clipboard_write(&body);
        })
    };
    let reply: Rc<dyn Fn()> = {
        let store = store.clone();
        let event = m.clone();
        Rc::new(move || {
            if !event.is_redacted && !event.event_id.is_empty() {
                store.cancel_message_edit();
                store.reply_to.set(Some(event.clone()));
            }
        })
    };
    let pin: Rc<dyn Fn()> = {
        let store = store.clone();
        let (room_id, event_id) = (room_id.clone(), event_id.clone());
        let redacted = m.is_redacted;
        Rc::new(move || {
            if can_pin && !event_id.is_empty() && (!redacted || pinned) {
                let _ = store.commands.send(Command::PinEvent {
                    room_id: room_id.clone(),
                    event_id: event_id.clone(),
                    pin: !pinned,
                });
            }
        })
    };
    use crate::settings::{MediaPreviewsMode, MessageDoubleTapAction, MessageRightClickAction};
    let on_secondary_click: Rc<dyn Fn()> = match settings.message_right_click_action {
        MessageRightClickAction::Menu => on_long_press.clone(),
        MessageRightClickAction::Copy => copy.clone(),
        MessageRightClickAction::Reply => reply.clone(),
        MessageRightClickAction::Pin => pin.clone(),
        MessageRightClickAction::Nothing => Rc::new(|| {}),
    };

    let react_store = store.clone();
    let react_room = room_id.clone();
    let react_event = event_id.clone();
    let react_thread = if in_thread {
        store.thread_root_id.get()
    } else {
        None
    };
    let on_react: Rc<dyn Fn(String)> = Rc::new(move |key: String| {
        if !can_react || react_event.is_empty() {
            return;
        }
        react_store.react(&react_room, &react_event, react_thread.as_deref(), key);
    });

    let thread_store = store.clone();
    let thread_room = room_id.clone();
    let route_store = store.clone();
    let thread_root = m.thread_root_event_id.clone().or_else(|| {
        (m.thread_reply_count.unwrap_or(0) > 0 && !event_id.is_empty()).then(|| event_id.clone())
    });
    let on_open_thread: Option<Rc<dyn Fn()>> = match thread_root.filter(|_| {
        !in_thread
            && store
                .protocol_capabilities()
                .is_none_or(|caps| caps.threads)
    }) {
        Some(root) => Some(Rc::new(move || {
            route_store.open_thread(
                thread_room.clone(),
                root.clone(),
                thread_store.active_room_name.get(),
                None,
            );
        })),
        None => None,
    };

    let on_double_click = match settings.message_double_tap_action {
        MessageDoubleTapAction::React if can_react && !m.is_redacted && !event_id.is_empty() => {
            let react = on_react.clone();
            let emoji = settings.message_double_tap_reaction.clone();
            Some(Rc::new(move || react(emoji.clone())) as Rc<dyn Fn()>)
        }
        MessageDoubleTapAction::Copy => Some(copy.clone()),
        MessageDoubleTapAction::Reply => Some(reply.clone()),
        MessageDoubleTapAction::Pin => Some(pin.clone()),
        _ => None,
    };
    let preview_blocked = match settings.media_previews {
        MediaPreviewsMode::On => false,
        MediaPreviewsMode::Private => !is_dm,
        MediaPreviewsMode::Off => true,
    } && !store.revealed_media.get().contains(&m.item_id);
    let on_show_preview = preview_blocked.then(|| {
        let store = store.clone();
        let item_id = m.item_id.clone();
        Rc::new(move || {
            let mut revealed = store.revealed_media.get();
            revealed.insert(item_id.clone());
            store.revealed_media.set(revealed);
        }) as Rc<dyn Fn()>
    });
    let selecting = store.message_selection.get();
    let select: Rc<dyn Fn()> = {
        let store = store.clone();
        let id = event_id.clone();
        Rc::new(move || {
            if !id.is_empty() {
                store.toggle_message_selection(&id);
            }
        })
    };
    let on_secondary_click = if selecting {
        select.clone()
    } else {
        on_secondary_click
    };
    let on_double_click = if selecting { None } else { on_double_click };
    let row_long_press = if selecting {
        select.clone()
    } else {
        on_long_press.clone()
    };
    let modifier_long_press = row_long_press.clone();
    let mut row_modifier = secondary_click(
        ripple_clickable(theme().on_surface)
            .fill_max_width()
            .on_long_click(move || modifier_long_press()),
        on_secondary_click.clone(),
    );
    if let Some(on_double_click) = on_double_click.clone() {
        row_modifier = row_modifier.on_double_click(move || on_double_click());
    }
    let args = BubbleArgs {
        is_mine,
        grouped_prev,
        grouped_next,
        is_pinned: pinned,
        is_dm,
        show_message_avatars: settings.show_message_avatars,
        show_username_in_dms: settings.show_username_in_dms,
        show_reaction_avatars: settings.show_reaction_avatars,
        animate_content: settings.bubble_animations && !settings.reduce_motion,
        preview_blocked,
        use_24_hour: settings.use_24_hour_time,
        thread_count: m.thread_reply_count.filter(|count| *count > 0),
        show_thread_count: settings.show_thread_reply_count,
        thread_unread: store.thread_unread.get().get(&m.event_id).cloned(),
        thread_unread_indicator: settings.thread_unread_indicator,
        on_long_press: row_long_press,
        on_secondary_click,
        on_double_click,
        on_react,
        on_open_attachment,
        on_show_preview,
        on_reply_preview_click: m
            .reply_to_event_id
            .clone()
            .filter(|_| !selecting)
            .map(|reply| Rc::new(move || on_reply_jump(reply.clone())) as Rc<dyn Fn()>),
        on_open_thread,
        on_sender_click: (!is_mine && !selecting).then(|| {
            let store = store.clone();
            let target = RoomMemberTarget::new(
                room_id.clone(),
                m.sender.clone(),
                m.sender_display_name.clone(),
                m.sender_avatar_url.clone(),
                "",
            );
            Rc::new(move || store.select_room_member(target.clone())) as Rc<dyn Fn()>
        }),
    };

    let bubble = if m.sticker.is_some() {
        sticker_message(store.clone(), m, &args)
    } else {
        message_bubble(store.clone(), m, &args)
    };
    let bubble = {
        let is_highlighted = highlighted.as_deref() == Some(event_id.as_str());
        let alpha = repose_ui::anim::animate_f32_from(
            format!("timeline:highlight:{event_id}"),
            0.0,
            if is_highlighted { 1.0 } else { 0.0 },
            AnimationSpec::tween(
                Duration::from_millis(900),
                Easing::Custom(CubicBezier::new(0.0, 0.0, 0.2, 1.0)),
            ),
        );
        Box(Modifier::new()
            .fill_max_width()
            .background(theme().primary.with_alpha_f32(0.14 * alpha)))
        .child(bubble)
    };
    if selecting && !event_id.is_empty() {
        let selected = store.selected_messages.get().contains(&event_id);
        let long_select = select.clone();
        return Box(row_modifier.background(if selected {
            theme().primary.with_alpha_f32(0.08)
        } else {
            Color::TRANSPARENT
        }))
        .child((
            bubble,
            Box(Modifier::new()
                .absolute()
                .inset(
                    Some(Dp::ZERO),
                    Some(Dp::ZERO),
                    Some(Dp::ZERO),
                    Some(Dp::ZERO),
                )
                .on_click(move || select())
                .on_long_click(move || long_select())),
        ));
    }
    if selecting || event_id.is_empty() {
        return Box(row_modifier).child(bubble);
    }
    use crate::settings::MessageSwipeAction;
    let settings = store.settings.get();
    let allowed = |action| {
        if in_thread && action != MessageSwipeAction::Reply {
            MessageSwipeAction::Nothing
        } else {
            action
        }
    };
    let (right, left) = if is_mine {
        (
            settings.message_swipe_left_action,
            settings.message_swipe_right_action,
        )
    } else {
        (
            settings.message_swipe_right_action,
            settings.message_swipe_left_action,
        )
    };
    let (right, left) = (allowed(right), allowed(left));
    let visual = crate::components::core::message_swipe_visual;
    let swipe_reply = reply.clone();
    let swipe_pin = pin.clone();
    let action = Rc::new({
        let store = store.clone();
        let event = m.clone();
        move |is_right: bool| {
            let action = if is_right { right } else { left };
            match action {
                MessageSwipeAction::Reply => swipe_reply(),
                MessageSwipeAction::React => store.message_actions.set(Some(event.clone())),
                MessageSwipeAction::Pin => swipe_pin(),
                MessageSwipeAction::Copy => {
                    let _ = crate::platform::clipboard_write(&event.body);
                }
                MessageSwipeAction::Nothing => {}
            }
        }
    });
    crate::components::core::swipe_row(
        row_modifier,
        &format!("message-swipe:{event_id}"),
        visual(right),
        visual(left),
        action,
        bubble,
        true,
    )
}

pub(super) fn selected_message_bars(
    store: &Rc<Store>,
    room: &str,
    messages: &[MessageEvent],
    show_share: bool,
) -> (View, View, View) {
    use repose_material::material3::{
        ButtonConfig, ButtonDefaults, Surface, SurfaceConfig, TextButton,
    };
    let th = theme();
    let selected = store.selected_messages.get();
    let clear = store.clone();
    let select_all = store.clone();
    let ids = messages
        .iter()
        .filter(|message| !message.event_id.is_empty())
        .map(|message| message.event_id.clone())
        .collect::<Vec<_>>();
    let top = TopAppBar(
        Text(l10n::text_count("n_selected", selected.len() as u64)),
        None,
        Some(icon_button(Symbols::close, move || {
            clear.clear_message_selection()
        })),
        vec![icon_button(Symbols::select_all, move || {
            select_all.selected_messages.set(ids.clone())
        })],
        TopAppBarConfig {
            colors: repose_material::material3::TopAppBarColors {
                container_color: th.primary_container,
                scrolled_container_color: th.primary_container,
                ..repose_material::material3::TopAppBarColors::default()
            },
            ..Default::default()
        },
    );
    let picked = messages
        .iter()
        .filter(|message| selected.contains(&message.event_id))
        .collect::<Vec<_>>();
    let mut share_texts: Vec<String> = Vec::new();
    let mut attachments = Vec::new();
    for message in &picked {
        if let Some(attachment) = &message.attachment {
            attachments.push(attachment.clone());
            if format::is_media_caption(message) {
                share_texts.push(message.body.trim().to_string());
            }
        } else if message.sticker.is_none() {
            let text = message.body.trim();
            if !text.is_empty() {
                share_texts.push(text.to_string());
            }
        }
    }
    let sharer = store.clone();
    let forward_store = store.clone();
    let forward_room = room.to_owned();
    let picked_ids = picked
        .iter()
        .filter(|message| !message.event_id.is_empty())
        .map(|message| message.event_id.clone())
        .collect::<Vec<_>>();
    let delete_room = room.to_owned();
    let text_icon_button = |icon, label: String, click: Rc<dyn Fn()>| {
        TextButton(
            Modifier::new(),
            move || click(),
            ButtonConfig {
                content_padding: Some(ButtonDefaults::CONTENT_PADDING),
                ..Default::default()
            },
            move || {
                Row(Modifier::new().gap(Dp(6.0)).align_items(AlignItems::CENTER))
                    .child((Icon(icon).size(Sp(24.0)), Text(label).single_line()))
            },
        )
    };
    let mut actions = Vec::new();
    if show_share {
        actions.push(text_icon_button(
            Symbols::share,
            l10n::text("share"),
            Rc::new(move || {
                if attachments.is_empty() && share_texts.is_empty() {
                    crate::app::show_snackbar(l10n::text("nothing_to_share"));
                    return;
                }
                for attachment in &attachments {
                    let _ = sharer.commands.send(Command::DownloadAttachment {
                        key: attachment.mxc_uri.clone(),
                        attachment: attachment.clone(),
                        destination: crate::store::AttachmentDownload::reveal(attachment),
                    });
                }
                if attachments.is_empty()
                    && !share_texts.is_empty()
                    && crate::platform::clipboard_write(&share_texts.join("\n\n")).is_ok()
                {
                    crate::app::show_snackbar(l10n::text("copied_to_clipboard"));
                }
                sharer.clear_message_selection();
            }),
        ));
    }
    {
        let forward_ids = picked_ids.clone();
        actions.push(text_icon_button(
            Symbols::forward,
            l10n::text("forward"),
            Rc::new(move || {
                forward_store.push_route(Route::ForwardPicker {
                    room_id: forward_room.clone(),
                    event_ids: forward_ids.clone(),
                });
                forward_store.clear_message_selection();
            }),
        ));
    }
    {
        let delete_store = store.clone();
        actions.push(text_icon_button(
            Symbols::delete,
            l10n::text("delete"),
            Rc::new(move || {
                if !picked_ids.is_empty() {
                    let _ = delete_store.commands.send(Command::RedactEvents {
                        room_id: delete_room.clone(),
                        event_ids: picked_ids.clone(),
                    });
                }
                delete_store.clear_message_selection();
            }),
        ));
    }
    let bottom = Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            color: th.surface_container,
            tonal_elevation: Dp(3.0),
            shape_radius: Dp::ZERO,
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding(Dp(8.0))
                .justify_content(JustifyContent::SPACE_EVENLY))
            .with_children(actions)
        },
    );
    (top, bottom, Box(Modifier::new()))
}

#[derive(Default)]
struct TimelineJump {
    lookup: crate::request::Request<Option<String>>,
    page: crate::request::HistoryRequest,
    search: RefCell<Option<JumpSearch>>,
}

struct JumpSearch {
    day: Option<std::ops::Range<i64>>,
    event_id: Option<String>,
    pages: u8,
    phase: JumpPhase,
}

#[derive(Clone, Copy)]
enum JumpPhase {
    Lookup,
    ThreadLookup,
    Snapshot(Instant),
    Sync(Instant),
    Ready,
    Loading,
    Exhausted,
}

impl JumpSearch {
    fn target(&self, events: &[MessageEvent]) -> Option<usize> {
        if let Some(id) = &self.event_id {
            return events.iter().position(|event| event.event_id == *id);
        }
        let day = self.day.as_ref()?;
        let end = day.end.max(0) as u64;
        if events.first()?.timestamp_ms >= end {
            return None;
        }
        let last = events.iter().rposition(|event| event.timestamp_ms < end)?;
        Some(
            events[..=last]
                .iter()
                .position(|event| event.timestamp_ms >= day.start.max(0) as u64)
                .unwrap_or(last),
        )
    }

    fn waiting(until: Instant) -> bool {
        let now = Instant::now();
        if until <= now {
            return false;
        }
        repose_core::timer::scoped_delay_with_key(until, until - now, repose_core::request_frame);
        true
    }
}

impl TimelineJump {
    fn begin_event(&self, store: &Store, room: String, id: String) {
        self.lookup.clear();
        self.page.clear();
        self.search.take();
        store.focus_room_event(&room, None);
        let all = store.messages.get();
        let known = all.iter().find(|m| m.event_id == id);
        let root = store
            .pinned_details
            .get()
            .get(&id)
            .and_then(Option::as_ref)
            .or(known)
            .and_then(|m| m.thread_root_event_id.clone());
        if let Some(root) = root {
            store.open_thread(room, root, store.active_room_name.get(), Some(id));
            return;
        }
        let phase = if known.is_some() {
            JumpPhase::Snapshot(Instant::now() + Duration::from_secs(15))
        } else {
            let eid = id.clone();
            self.lookup.start(store, move |client| async move {
                Ok(client
                    .event_details(room, eid)
                    .await?
                    .and_then(|m| m.thread_root_event_id))
            });
            JumpPhase::ThreadLookup
        };
        self.search.replace(Some(JumpSearch {
            day: None,
            event_id: Some(id),
            pages: 0,
            phase,
        }));
    }

    fn begin(&self, store: &Store, room: String, day: std::ops::Range<i64>) {
        self.page.clear();
        let start = day.start;
        self.search.replace(Some(JumpSearch {
            day: Some(day),
            event_id: None,
            pages: 0,
            phase: JumpPhase::Lookup,
        }));
        store.focus_room_event(&room, None);
        self.lookup.start(store, move |client| async move {
            client.event_at_timestamp(room, start, false).await
        });
    }

    fn finish_page(&self, events: &[MessageEvent]) {
        let Some(result) = self.page.take(events) else {
            return;
        };
        let mut active = self.search.borrow_mut();
        let Some(search) = active.as_mut() else {
            return;
        };
        let JumpPhase::Loading = search.phase else {
            return;
        };
        search.phase = match result {
            Ok(true) => JumpPhase::Ready,
            Ok(false) | Err(_) => JumpPhase::Exhausted,
        };
    }

    fn advance(
        &self,
        store: &Store,
        room: &str,
        events: &[MessageEvent],
        history_pending: bool,
    ) -> Option<usize> {
        let mut active = self.search.borrow_mut();
        let search = active.as_mut()?;
        if matches!(search.phase, JumpPhase::Lookup | JumpPhase::ThreadLookup) {
            let result = self.lookup.take()?.ok().and_then(|id| id.as_ref().clone());
            if search.day.is_some() {
                search.event_id = result;
            } else if let Some(root) = result {
                let id = search.event_id.take();
                *active = None;
                store.open_thread(room.to_owned(), root, store.active_room_name.get(), id);
                return None;
            }
            search.phase = JumpPhase::Snapshot(Instant::now() + Duration::from_secs(15));
        }
        loop {
            let waiting_for_snapshot = matches!(search.phase, JumpPhase::Snapshot(until)
                if store.timeline_loading.get() && JumpSearch::waiting(until));
            if (!waiting_for_snapshot || search.event_id.is_some())
                && let Some(index) = search.target(events)
            {
                *active = None;
                return Some(index);
            }
            search.phase = match search.phase {
                JumpPhase::Snapshot(_) if waiting_for_snapshot => return None,
                JumpPhase::Snapshot(_) if search.event_id.is_some() => {
                    JumpPhase::Sync(Instant::now() + Duration::from_millis(120 * 18))
                }
                JumpPhase::Snapshot(_) => JumpPhase::Ready,
                JumpPhase::Sync(until) if JumpSearch::waiting(until) => return None,
                JumpPhase::Sync(_) => JumpPhase::Ready,
                JumpPhase::Loading | JumpPhase::Lookup | JumpPhase::ThreadLookup => return None,
                JumpPhase::Ready if search.pages < 30 => {
                    if !history_pending && !self.page.pending() {
                        search.pages += 1;
                        search.phase = JumpPhase::Loading;
                        self.page.start(store, room.to_owned(), None, 50);
                    }
                    return None;
                }
                JumpPhase::Ready | JumpPhase::Exhausted => {
                    if search.day.is_none() || search.event_id.take().is_none() {
                        let label = if search.day.is_none() {
                            "message_not_found"
                        } else {
                            "jump_to_date_no_messages"
                        };
                        *active = None;
                        crate::app::show_snackbar(l10n::text(label));
                        return None;
                    }
                    search.pages = 0;
                    JumpPhase::Snapshot(Instant::now() + Duration::from_secs(15))
                }
            };
        }
    }
}

fn room_date_picker(
    store: &Rc<Store>,
    room_id: &str,
    opened: Rc<Signal<Option<u64>>>,
    jump: Rc<TimelineJump>,
) -> View {
    use chrono::Datelike;
    use repose_material::material3::{
        DatePickerDialog, DatePickerDialogConfig, DatePickerState, DialogState,
    };

    let dialog = remember_with_key(format!("timeline:date-dialog:{room_id}"), DialogState::new);
    let Some(epoch) = opened.get() else {
        return crate::components::core::dismiss_dialog(dialog);
    };
    dialog.show();
    let day = crate::components::format::local_from_epoch_ms(epoch as i64)
        .map(|time| time.date_naive())
        .unwrap_or_else(|| crate::components::format::local_now().date_naive());
    let picker = remember_with_key(dialog.key("calendar"), || {
        DatePickerState::new(day.year(), day.month(), day.day())
    });
    let close: Rc<dyn Fn()> = Rc::new(move || opened.set(None));
    let confirm: Rc<dyn Fn(i32, u32, u32)> = Rc::new({
        let store = store.clone();
        let room_id = room_id.to_owned();
        let close = close.clone();
        move |year, month, day| {
            close();
            if let Some(bounds) =
                chrono::NaiveDate::from_ymd_opt(year, month, day).and_then(format::local_day_bounds)
            {
                jump.begin(&store, room_id.clone(), bounds);
            }
        }
    });
    DatePickerDialog(
        dialog,
        picker,
        confirm,
        close,
        DatePickerDialogConfig {
            confirm_label: l10n::text("jump_to_date"),
            dismiss_label: l10n::text("cancel"),
            ..Default::default()
        },
    )
}

fn live_location_label(count: usize, name: &str) -> String {
    if count == 1 {
        l10n::text_with("banner_is_sharing", &[name])
    } else {
        l10n::text_with("banner_people_sharing", &[&count.to_string()])
    }
}

#[derive(Clone)]
struct TimelinePosition {
    item_id: Option<String>,
    index: usize,
    offset: f32,
}

pub(crate) struct RoomTimelineState {
    list: Rc<LazyColumnState>,
    return_position: Signal<Option<TimelinePosition>>,
    positioned: Cell<bool>,
    page: Rc<crate::request::HistoryRequest>,
    history_end: Rc<Cell<bool>>,
}

impl Default for RoomTimelineState {
    fn default() -> Self {
        Self {
            list: Default::default(),
            return_position: signal(None),
            positioned: Cell::new(false),
            page: Default::default(),
            history_end: Default::default(),
        }
    }
}

#[derive(Clone)]
enum TimelineRow {
    Scheduled,
    Empty,
    Message(Rc<MessageEvent>),
    History,
}

#[derive(Default)]
struct AutoRead {
    epoch: u64,
    candidate: Option<(String, Instant)>,
    marked: Option<String>,
}

impl AutoRead {
    fn ready(&mut self, latest: Option<&MessageEvent>, epoch: u64) -> bool {
        let manual = std::mem::replace(&mut self.epoch, epoch) != epoch;
        let Some(latest) = latest.filter(|m| !m.event_id.trim().is_empty()) else {
            self.candidate = None;
            self.marked = None;
            return false;
        };
        let id = &latest.event_id;
        if manual {
            self.candidate = None;
            self.marked = Some(id.clone());
        }
        if self.marked.as_ref() == Some(id) {
            return false;
        }
        if self.candidate.as_ref().is_none_or(|(old, _)| old != id) {
            self.candidate = Some((id.clone(), Instant::now() + Duration::from_millis(150)));
        }
        if JumpSearch::waiting(self.candidate.as_ref().unwrap().1) {
            return false;
        }
        self.candidate = None;
        self.marked = Some(id.clone());
        true
    }
}

pub fn timeline_screen(store: Rc<Store>) -> View {
    crate::components::location_map::pump_timeline_location_maps();
    let title = store.active_room_name.get();
    let room_profile =
        store
            .active_room_profile_snapshot()
            .unwrap_or_else(|| sages_core::RoomProfile {
                room_id: String::new(),
                name: String::new(),
                topic: None,
                topic_html: None,
                member_count: 0,
                is_encrypted: false,
                is_dm: false,
                is_public: false,
                avatar_url: None,
                canonical_alias: None,
                alt_aliases: Vec::new(),
                room_version: None,
            });
    let settings_snapshot = store.settings.get();
    let room_id = store.active_room.get().unwrap_or_default();
    let revision = store.room_revision.get();
    let room_state = store.room_timeline.borrow().clone();
    let hide_deleted_after = settings_snapshot.hide_deleted_messages_after;
    let local_retention =
        (hide_deleted_after > 0.0).then_some((hide_deleted_after * 60_000.0) as u64);

    let verified = remember_with_key(format!("timeline:verified:{room_id}"), || signal(false));
    let verified_done = remember_with_key(format!("timeline:verified-done:{room_id}"), || {
        std::cell::Cell::new(false)
    });
    let verified_request = remember_with_key(
        format!("timeline:verified-request:{room_id}"),
        crate::request::Request::<bool>::new,
    );
    if !verified_done.get() && !verified_request.pending() {
        let room = room_id.clone();
        verified_request.start(&store, move |client| async move {
            Ok(client.all_users_verified(room).await)
        });
    }
    if let Some(result) = verified_request.take() {
        let value = result.ok().map(|value| *value).unwrap_or(false);
        verified.set(value);
        verified_done.set(true);
    }

    let highlight = remember_with_key(format!("timeline:highlight:{revision}"), || {
        signal(None::<String>)
    });
    let clear_highlight = remember_with_key(format!("timeline:clear-highlight:{revision}"), || {
        repose_core::timer::Debouncer::new(Duration::from_millis(1600))
    });
    let jump = remember_with_key(format!("timeline:jump:{revision}"), TimelineJump::default);
    if let Some(Route::Room {
        event_id: Some(id), ..
    }) = store.current_route()
    {
        jump.begin_event(&store, room_id.clone(), id);
    }

    let back = store.clone();

    let actions_state = remember_with_key("message_actions_sheet", || {
        repose_material::material3::SheetState::new(Dp(320.0))
    });
    let receipts_state = remember_with_key(
        "read_receipts_sheet",
        repose_material::material3::SheetState::modal,
    );
    let report_state = remember_with_key("report_content_dialog", {
        repose_material::material3::DialogState::new
    });
    let sticker_state = remember_with_key(
        "sticker_picker_sheet",
        repose_material::material3::SheetState::modal,
    );

    sync_sheet_request(&sticker_state, store.sticker_picker_open.get(), || {
        store.sticker_picker_open.set(false);
    });

    sync_sheet_request(&receipts_state, store.read_receipts.get().is_some(), || {
        store.read_receipts.set(None);
    });

    let me = store.active_user_id();
    let last_read = store.last_read.get();
    let retained_unread = remember_with_key(
        format!(
            "timeline:retained-unread:{revision}:{}",
            store.unread_retention_epoch.get()
        ),
        || RefCell::new(None::<String>),
    );

    let derived_cache = remember_with_key(format!("timeline:derived:{room_id}"), || {
        std::cell::RefCell::new(
            None::<(TimelineCacheKey, Rc<Vec<MessageEvent>>, Rc<TimelineDerived>)>,
        )
    });
    let source_rc = store.messages.get();
    let now_ms = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let cache_key = TimelineCacheKey {
        source_ptr: Rc::as_ptr(&source_rc) as usize,
        me: me.clone(),
        last_read: last_read.clone(),
        hide_deleted_bits: hide_deleted_after.to_bits(),
        visibility_bits: visibility_settings_bits(&settings_snapshot),
        room_retention: store.room_retention.get(),
        is_dm: room_profile.is_dm,
        is_public: room_profile.is_public,
        link_previews: settings_snapshot.link_previews,
        room_encrypted: room_profile.is_encrypted,
        minute: now_ms / 60_000,
    };
    let derived = {
        let mut slot = derived_cache.borrow_mut();
        let cached_hit = slot.as_ref().is_some_and(|(k, source, derived)| {
            *k == cache_key
                && Rc::ptr_eq(source, &source_rc)
                && derived
                    .next_retention_expiry
                    .is_none_or(|expires| now_ms < expires)
        });
        if cached_hit {
            let derived = slot.as_ref().unwrap().2.clone();
            if let Some(expires) = derived.next_retention_expiry {
                repose_core::timer::scoped_delay_with_key(
                    (room_id.clone(), expires),
                    Duration::from_millis(expires.saturating_sub(now_ms)),
                    repose_core::request_frame,
                );
            }
            derived
        } else {
            let mut plain = (*source_rc).clone();
            plain.retain(|event| event.thread_root_event_id.is_none());
            for event in &plain {
                store.ensure_link_preview(event, room_profile.is_encrypted);
            }
            plain.retain(|event| {
                !hidden_by_system_visibility(
                    event,
                    &settings_snapshot,
                    room_profile.is_dm,
                    room_profile.is_public,
                )
            });
            let mut next_retention_expiry = None;
            if let Some(retention) = local_retention
                .into_iter()
                .chain(store.room_retention.get())
                .min()
            {
                plain.retain(|message| {
                    !message.is_redacted || message.timestamp_ms.saturating_add(retention) > now_ms
                });
                if let Some(expires) = plain
                    .iter()
                    .filter(|message| message.is_redacted)
                    .map(|message| message.timestamp_ms.saturating_add(retention))
                    .min()
                {
                    next_retention_expiry = Some(expires);
                    repose_core::timer::scoped_delay_with_key(
                        (room_id.clone(), expires),
                        Duration::from_millis(expires.saturating_sub(now_ms)),
                        repose_core::request_frame,
                    );
                }
            }
            let sender_profiles: std::collections::HashMap<
                String,
                (Option<String>, Option<String>),
            > = plain
                .iter()
                .fold(std::collections::HashMap::new(), |mut map, m| {
                    map.entry(m.sender.clone()).or_insert_with(|| {
                        (m.sender_display_name.clone(), m.sender_avatar_url.clone())
                    });
                    map
                });
            let (unread, boundary_loaded) =
                first_unread(&source_rc, &plain, last_read.as_ref(), me.as_deref());
            let mut grouping: Vec<_> = plain
                .iter()
                .enumerate()
                .map(|(index, m)| {
                    let grouped_prev = index
                        .checked_sub(1)
                        .and_then(|prev| plain.get(prev))
                        .is_some_and(|prev| format::is_same_message_group(prev, m));
                    let grouped_next = plain
                        .get(index + 1)
                        .is_some_and(|next| format::is_same_message_group(m, next));
                    let prev = index.checked_sub(1).map(|i| &plain[i]);
                    let date = format::format_date(m.timestamp_ms);
                    let day = prev.is_none_or(|p| format::format_date(p.timestamp_ms) != date);
                    let next_day = plain
                        .get(index + 1)
                        .is_some_and(|next| format::format_date(next.timestamp_ms) != date);
                    let is_from_me = me.as_deref() == Some(m.sender.as_str());
                    (
                        is_from_me,
                        grouped_prev && !day,
                        grouped_next && !next_day,
                        day,
                    )
                })
                .collect();
            grouping.reverse();
            let chronological = Rc::new(plain.clone());
            let plain_reversed: Vec<MessageEvent> = plain.iter().rev().cloned().collect();
            let item_ids: Vec<String> = plain_reversed.iter().map(|m| m.item_id.clone()).collect();
            let messages_rc: Vec<Rc<MessageEvent>> =
                plain_reversed.iter().map(|m| Rc::new(m.clone())).collect();
            let built = Rc::new(TimelineDerived {
                messages: Rc::new(messages_rc),
                plain: Rc::new(plain_reversed),
                chronological,
                grouping: Rc::new(grouping),
                unread,
                boundary_loaded,
                sender_profiles: Rc::new(sender_profiles),
                item_ids: Rc::new(item_ids),
                next_retention_expiry,
            });
            *slot = Some((cache_key.clone(), source_rc.clone(), built.clone()));
            built
        }
    };
    let messages = derived.messages.clone();
    let grouping = derived.grouping.clone();
    let sender_profiles = derived.sender_profiles.clone();
    let latest_outgoing = messages
        .iter()
        .find(|message| {
            me.as_deref() == Some(message.sender.as_str())
                && !is_system_like(message)
                && !message.is_redacted
        })
        .map(|message| message.item_id.clone());
    let message_count = messages.len();
    let date_open = remember_with_key(format!("timeline:date-open:{room_id}"), || signal(None));
    let date_for_rows = date_open.clone();
    let date_dialog = room_date_picker(&store, &room_id, date_open.clone(), jump.clone());
    let (scheduled_section, schedule_overlay) =
        crate::components::scheduled::timeline_section(&store, &room_id);
    let timeline_start = usize::from(scheduled_section.is_some());
    let render_store = store.clone();
    let copy_messages = derived.plain.clone();
    let viewer_events = derived.chronological.clone();
    let list = room_state.list.clone();
    let return_position = room_state.return_position.clone();
    let reply_jump: Rc<dyn Fn(String)> = Rc::new({
        let store = store.clone();
        let room_id = room_id.clone();
        let list = list.clone();
        let return_position = return_position.clone();
        let item_ids = derived.item_ids.clone();
        move |event_id| {
            if let Some((index, offset)) = list.first_visible_item() {
                let message = index.checked_sub(timeline_start);
                return_position.set(Some(TimelinePosition {
                    item_id: message.and_then(|i| item_ids.get(i).cloned()),
                    index,
                    offset,
                }));
            }
            store.focus_room_event(&room_id, Some(event_id));
        }
    });
    let layout = list.layout_info();
    let first_item = list.first_visible_item();
    let near_bottom = !layout.visible_items.is_empty() && near_bottom(&layout, timeline_start);
    let at_newest = first_item.is_some_and(|(i, offset)| {
        i < timeline_start || (i == timeline_start && offset.round() == 0.0)
    });
    let page = room_state.page.clone();
    let action_state = remember_with_key(
        format!("timeline:actions:{room_id}"),
        crate::request::Request::<sages_core::RoomActionState>::new,
    );
    let action_started = remember_with_key(format!("timeline:actions-started:{room_id}"), || {
        Cell::new(false)
    });
    if !action_started.replace(true) {
        let rid = room_id.clone();
        action_state.start(&store, move |client| async move {
            client.room_action_state(rid).await
        });
    }
    let call_state = remember_with_key(
        format!("timeline:call:{room_id}"),
        crate::request::Request::<Option<sages_core::RoomCallState>>::new,
    );
    let call_started = remember_with_key(format!("timeline:call-started:{room_id}"), || {
        Cell::new(false)
    });
    if !call_started.replace(true) {
        let rid = room_id.clone();
        call_state.start(&store, move |client| async move {
            client.room_call_state(rid).await
        });
    }
    let upgrade_links = remember_with_key(
        format!("timeline:upgrade-links:{room_id}"),
        crate::request::Request::<Option<sages_core::RoomUpgradeLinks>>::new,
    );
    let upgrade_started = remember_with_key(format!("timeline:upgrade-started:{room_id}"), || {
        Cell::new(false)
    });
    if !upgrade_started.replace(true) {
        let rid = room_id.clone();
        upgrade_links.start(&store, move |client| async move {
            Ok(client.room_upgrade_links(rid).await)
        });
    }
    let history_end = room_state.history_end.clone();
    let previous_page = remember_with_key(format!("timeline:page-tail:{revision}"), || {
        RefCell::new(None)
    });
    let positioned = &room_state.positioned;
    let seek_attempts =
        remember_with_key(format!("timeline:unread-seek-attempts:{revision}"), || {
            Cell::new(0u32)
        });
    if let Some(result) = page.take(&source_rc) {
        match result {
            Ok(has_more) => history_end.set(!has_more),
            Err(error) => {
                if !positioned.get() && seek_attempts.get() > 0 {
                    seek_attempts.set(30);
                }
                crate::app::show_snackbar(error);
            }
        }
    }
    let unread = derived.unread.map(|i| i + timeline_start);
    let divider = retained_unread
        .borrow()
        .clone()
        .filter(|id| messages.iter().any(|message| &message.event_id == id))
        .or_else(|| derived.unread.map(|i| messages[i].event_id.clone()));
    jump.finish_page(&source_rc);
    let seeking_jump = jump.search.borrow().is_some();
    let jump_index = jump.advance(&store, &room_id, &derived.chronological, page.pending());
    if let Some(index) = jump_index {
        positioned.set(true);
        highlight.set(Some(derived.chronological[index].event_id.clone()));
        let clear = highlight.clone();
        clear_highlight.call(move || clear.set(None));
    } else if seeking_jump {
        clear_highlight.cancel_pending();
        highlight.set_neq(None);
    }
    let was_positioned = positioned.get();
    let mut initial_index = None;
    let mut waiting_to_open_unread = false;
    if !seeking_jump
        && !positioned.get()
        && !store.timeline_loading.get()
        && me.as_ref().is_some_and(|id| !id.is_empty())
        && message_count > 0
        && first_item.is_some()
        && let Some(marker) = &last_read
    {
        if !settings_snapshot.open_at_unread
            || !at_newest
            || (marker.event_id.is_none() && marker.ts_ms.is_none())
        {
            positioned.set(true);
        } else {
            let seek = !derived.boundary_loaded
                && !history_end.get()
                && marker
                    .ts_ms
                    .is_some_and(|ts| messages.last().is_some_and(|m| m.timestamp_ms > ts));
            if seek && seek_attempts.get() < 30 {
                waiting_to_open_unread = true;
                if !page.pending() && !jump.page.pending() {
                    seek_attempts.set(seek_attempts.get() + 1);
                    page.start(&store, room_id.clone(), None, 50);
                }
            } else {
                initial_index = if seek {
                    Some(timeline_start + message_count - 1)
                } else {
                    unread
                };
                positioned.set(true);
            }
        }
    }
    let read = remember_with_key(format!("timeline:read:{revision}"), || {
        RefCell::new(AutoRead {
            epoch: store.unread_retention_epoch.get(),
            ..Default::default()
        })
    });
    let candidate = messages.first().filter(|message| {
        positioned.get()
            && !seeking_jump
            && initial_index.is_none()
            && !store.timeline_loading.get()
            && !store.app_in_background.get()
            && !store.app_locked.get()
            && store.window_focused.get()
            && matches!(store.current_route(), Some(Route::Room { .. }))
            && settings_snapshot.auto_mark_read_trigger
                == crate::settings::AutoMarkReadTrigger::WhileOpen
            && !list.is_scroll_in_progress()
            && !list.can_scroll_backward()
            && layout
                .visible_items
                .iter()
                .any(|row| row.key == stable_u64(&message.item_id))
    });
    if read.borrow_mut().ready(
        candidate.map(Rc::as_ref),
        store.unread_retention_epoch.get(),
    ) {
        retained_unread.replace(divider.clone());
        store.mark_room_read(&room_id);
    }
    if settings_snapshot.auto_back_pagination
        && !store.timeline_loading.get()
        && !seeking_jump
        && !jump.page.pending()
        && !waiting_to_open_unread
        && !room_id.is_empty()
        && !history_end.get()
        && !page.pending()
        && layout
            .visible_items
            .last()
            .is_some_and(|item| item.index + 6 >= layout.total_items_count)
        && let Some(oldest) = messages.last()
        && previous_page.borrow().as_ref() != Some(&oldest.item_id)
    {
        *previous_page.borrow_mut() = Some(oldest.item_id.clone());
        page.start(&store, room_id.clone(), None, 50);
    }
    let search = store.clone();
    let search_id = room_id.clone();
    let is_dm = room_profile.is_dm;
    let image = avatar(
        &store,
        &title,
        room_profile.avatar_url.as_deref(),
        Dp(40.0),
        theme().primary_container,
        theme().on_primary_container,
    );
    let info_title = store.clone();
    let title_id = room_id.clone();
    let title_text = Text(title.clone())
        .type_style(theme().typography.title_medium)
        .single_line()
        .overflow_ellipsize();
    let mut labels = vec![if verified.get() {
        Row(Modifier::new().gap(Dp(4.0)).align_items(AlignItems::CENTER)).child((
            Icon(Symbols::verified_filled)
                .size(Sp(16.0))
                .color(crate::theme::VERIFIED)
                .semantics(Semantics::new(Role::Image).with_label(l10n::text("verified"))),
            title_text,
        ))
    } else {
        title_text
    }];
    let typing = store.typing_users.get();
    labels.push(repose_ui::anim_ext::AnimatedVisibilityLazy(
        !typing.is_empty(),
        || {
            Row(Modifier::new().gap(Dp(4.0)).align_items(AlignItems::CENTER)).child((
                crate::components::core::typing_dots(),
                Text(format::format_typing_text(&typing))
                    .type_style(theme().typography.body_small)
                    .color(theme().primary),
            ))
        },
        AnimatedVisibilityConfig {
            key: "timeline:typing".to_owned(),
            enter: EnterTransition::fade_in(),
            exit: ExitTransition::fade_out(),
            ..Default::default()
        },
    ));
    let oldest_item_id = messages
        .last()
        .map(|message| message.item_id.clone())
        .unwrap_or_default();
    let mut beginning_chip: Option<View> = None;
    let mut load_row: Option<View> = None;
    if !oldest_item_id.is_empty() {
        if history_end.get() {
            beginning_chip = Some(
                Center(Modifier::new().fill_max_width().padding(Dp(8.0))).child(
                    Box(Modifier::new()
                        .clip_rounded(Dp(20.0))
                        .background(theme().colors.surface_container_low)
                        .border(Dp(1.0), theme().outline.with_alpha_f32(0.5), Dp(20.0))
                        .padding_values(repose_core::PaddingValues {
                            left: Dp(16.0),
                            right: Dp(16.0),
                            top: Dp(8.0),
                            bottom: Dp(8.0),
                        }))
                    .child(
                        Text(l10n::text("beginning_of_conversation"))
                            .type_style(theme().typography.label_large)
                            .color(theme().on_surface_variant.with_alpha_f32(0.38)),
                    ),
                ),
            );
        } else {
            let p_page = page.clone();
            let pending =
                p_page.pending() || jump.page.pending() || seeking_jump || waiting_to_open_unread;
            let p_store = store.clone();
            let p_room = room_id.clone();
            let p_prev = previous_page.clone();
            let p_end = history_end.clone();
            let oldest = oldest_item_id.clone();
            load_row = Some(
                Center(Modifier::new().fill_max_width().padding(Dp(16.0))).child({
                    let click = move || {
                        if p_page.pending() || p_end.get() {
                            return;
                        }
                        *p_prev.borrow_mut() = Some(oldest.clone());
                        p_page.start(&p_store, p_room.clone(), None, 50);
                    };
                    if pending {
                        CircularWavyProgressIndicator(
                            None,
                            CircularWavyProgressIndicatorConfig {
                                size: Dp(24.0),
                                ..Default::default()
                            },
                        )
                    } else {
                        OutlinedButton(Modifier::new(), click, Default::default(), move || {
                            Text(l10n::text("load_earlier_messages"))
                        })
                    }
                }),
            );
        }
    }
    let history_banner = if history_end.get() {
        beginning_chip.clone()
    } else {
        load_row.clone()
    };
    let mut list_items = Vec::with_capacity(message_count + 2);
    if scheduled_section.is_some() {
        list_items.push(TimelineRow::Scheduled);
    }
    if messages.is_empty() && !store.timeline_loading.get() && store.timeline_error.get().is_none()
    {
        list_items.push(TimelineRow::Empty);
    }
    list_items.extend(messages.iter().cloned().map(TimelineRow::Message));
    if history_banner.is_some() {
        list_items.push(TimelineRow::History);
    }
    let visible_date = layout.visible_items.iter().rev().find_map(|item| {
        let TimelineRow::Message(message) = list_items.get(item.index)? else {
            return None;
        };
        (stable_u64(&message.item_id) == item.key).then_some(message.timestamp_ms)
    });
    let scroll_date_label =
        remember_with_key(format!("timeline:scroll-date-label:{room_id}"), || {
            Cell::new(None)
        });
    if message_count == 0 || store.timeline_loading.get() {
        scroll_date_label.set(None);
    } else if let Some(epoch) = visible_date {
        scroll_date_label.set(Some(epoch));
    }
    let show_scroll_date =
        remember_with_key(format!("timeline:show-scroll-date:{room_id}"), || {
            signal(false)
        });
    let hide_scroll_date =
        remember_with_key(format!("timeline:hide-scroll-date:{room_id}"), || {
            repose_core::timer::Debouncer::new(Duration::from_millis(750))
        });
    let was_scrolling = remember_with_key(format!("timeline:date-was-scrolling:{room_id}"), || {
        Cell::new(false)
    });
    let floating_date_enabled = store.settings.get().floating_date;
    let scrolling = list.is_scroll_in_progress();
    let label_epoch = scroll_date_label.get();
    if !floating_date_enabled || label_epoch.is_none() {
        was_scrolling.set(false);
        hide_scroll_date.cancel_pending();
        show_scroll_date.set_neq(false);
    } else if scrolling && visible_date.is_some() && !waiting_to_open_unread {
        was_scrolling.set(true);
        hide_scroll_date.cancel_pending();
        show_scroll_date.set_neq(true);
    } else if was_scrolling.replace(false) {
        let visible = show_scroll_date.clone();
        hide_scroll_date.call(move || visible.set_neq(false));
    }
    let render_profiles = sender_profiles.clone();
    let render_row = move |item: TimelineRow, index: usize| {
        let m = match item {
            TimelineRow::Scheduled => return scheduled_section.as_ref().unwrap().clone(),
            TimelineRow::Empty => {
                return Box(Modifier::new()
                    .fill_max_width()
                    .padding_values(crate::components::core::pad_v(Dp(64.0))))
                .child(crate::components::core::empty_state(
                    Icon(Symbols::chat_bubble)
                        .size(Sp(64.0))
                        .color(theme().on_surface_variant.with_alpha_f32(0.6)),
                    l10n::text("no_messages_yet"),
                    Some(l10n::text("send_message_to_start")),
                    None,
                ));
            }
            TimelineRow::History => return history_banner.as_ref().unwrap().clone(),
            TimelineRow::Message(m) => m,
        };
        let (mine, prev, next, day) = grouping[index - timeline_start];
        let mut nodes = Vec::new();
        let bubble_like = !is_system_like(&m)
            && !matches!(m.event_type, EventType::Location | EventType::LiveLocation);
        if day && bubble_like {
            let epoch = m.timestamp_ms;
            let date = date_for_rows.clone();
            nodes.push(day_divider(
                format::format_timeline_date(epoch, &l10n::text("today"), &l10n::text("yesterday")),
                move || date.set(Some(epoch)),
            ));
        }
        if divider.as_ref() == Some(&m.event_id) {
            nodes.push(unread_divider());
        }
        nodes.push(message_row(
            render_store.clone(),
            &m,
            mine,
            prev,
            next,
            is_dm,
            MessageTimeline::Room {
                jump: reply_jump.clone(),
                highlighted: highlight.get(),
            },
        ));
        let receipt_entries: Vec<sages_core::SeenByEntry> = if is_dm || !bubble_like {
            Vec::new()
        } else {
            m.read_receipts
                .iter()
                .map(|receipt| {
                    let (display_name, avatar_url) = render_profiles
                        .get(&receipt.user_id)
                        .cloned()
                        .unwrap_or((None, None));
                    sages_core::SeenByEntry {
                        user_id: receipt.user_id.clone(),
                        display_name,
                        avatar_url,
                        ts_ms: receipt.ts_ms,
                    }
                })
                .collect()
        };
        let show_receipts =
            !receipt_entries.is_empty() && render_store.settings.get().show_read_receipt_avatars;
        if show_receipts {
            nodes.push(Box(Modifier::new().height(Dp(1.0))));
            let store = render_store.clone();
            let event_id = m.event_id.clone();
            let entries = receipt_entries.clone();
            nodes.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .justify_content(if mine {
                        JustifyContent::END
                    } else {
                        JustifyContent::START
                    })
                    .padding_values(crate::components::core::pad_hv(Dp(16.0), Dp(2.0))))
                .child(seen_by_chip(
                    store.clone(),
                    entries.clone(),
                    Rc::new(move || {
                        store.read_receipts.set(Some(crate::store::ReadReceiptsUi {
                            event_id: event_id.clone(),
                            entries: entries.clone(),
                        }));
                    }),
                )),
            );
        }
        use sages_core::SendState;
        let sending = |state| matches!(state, Some(SendState::Sending | SendState::Retrying));
        let status = if sending(m.edit_send_state) {
            Some(l10n::text("saving_edit"))
        } else if sending(m.redaction_send_state) {
            Some(l10n::text("deleting"))
        } else if sending(m.send_state) {
            Some(l10n::text("sending"))
        } else if m.send_state == Some(SendState::Enqueued) {
            Some(l10n::text("queued"))
        } else if matches!(m.send_state, None | Some(SendState::Sent))
            && latest_outgoing.as_ref() == Some(&m.item_id)
        {
            if is_dm {
                if !m.read_receipts.is_empty() {
                    Some(l10n::text_with(
                        "seen",
                        &[&format::format_time(
                            m.timestamp_ms,
                            render_store.settings.get().use_24_hour_time,
                        )],
                    ))
                } else {
                    Some(l10n::text("delivered"))
                }
            } else if show_receipts {
                None
            } else {
                Some(l10n::text("delivered"))
            }
        } else {
            None
        };
        if let Some(status) = status {
            let th = theme();
            nodes.push(
                Box(Modifier::new()
                    .align_self(AlignSelf::END)
                    .margin_horizontal(Dp(16.0))
                    .margin_vertical(Dp(2.0))
                    .clip_rounded(Dp(12.0))
                    .background(th.primary.with_alpha(20))
                    .padding_values(crate::components::core::pad_hv(Dp(10.0), Dp(4.0))))
                .child(
                    Text(status)
                        .type_style(th.typography.label_small)
                        .color(th.on_primary_container.with_alpha_f32(0.85)),
                ),
            );
        }
        Column(Modifier::new().fill_max_width()).with_children(nodes)
    };
    let timeline = MeasuredLazyColumn(
        list_items,
        |item: &TimelineRow| match item {
            TimelineRow::Scheduled => stable_u64("timeline:scheduled"),
            TimelineRow::Empty => stable_u64("timeline:empty"),
            TimelineRow::Message(m) => stable_u64(&m.item_id),
            TimelineRow::History => stable_u64("timeline:history-banner"),
        },
        render_row,
        LazyColumnConfig {
            state: list.clone(),
            modifier: crate::components::core::mouse_drag_scroll(
                Modifier::new().fill_max_size(),
                list.clone(),
                settings_snapshot.drag_to_scroll,
                true,
            ),
            reverse_layout: true,
            content_padding: crate::components::core::pad_v(Dp(8.0)),
            ..Default::default()
        },
    );
    let last_content =
        remember_with_key(format!("timeline:follow:{revision}"), || RefCell::new(None));
    let content = (message_count, messages.first().map(|m| m.item_id.clone()));
    let changed = last_content.replace(Some(content.clone())).as_ref() != Some(&content);
    if let Some(index) = jump_index {
        list.scroll_to_item(timeline_start + message_count - 1 - index, 0.0);
    } else if let Some(index) = initial_index {
        list.scroll_to_item(index, 0.0);
    } else if changed && was_positioned && near_bottom && message_count > 0 && !seeking_jump {
        list.scroll_to_item(0, 0.0);
    }
    let mut layers = Vec::new();
    let wallpaper = store
        .room_wallpapers
        .get()
        .get(&room_id)
        .cloned()
        .or_else(|| store.wallpaper.get());
    if let Some(config) = wallpaper
        && let Some(url) = &config.url
    {
        store.request_image(url, 1280);
        if let Some(image) = store.image_handle(&format!("{url}@1280")) {
            layers.push(
                Image(
                    Modifier::new()
                        .fill_max_size()
                        .alpha(config.opacity)
                        .blur(Dp(config.blur)),
                    image,
                )
                .image_fit(repose_core::ImageFit::Cover),
            );
        }
    }
    layers.push(timeline);
    let fab_theme = theme();
    let fab_list = list.clone();
    let mut fab_children = Vec::new();
    let return_to = return_position.get();
    let can_return = return_to.is_some();
    if !can_return
        && let Some(index) = unread
        && first_item.is_some_and(|(visible, _)| visible.abs_diff(index) > 2)
    {
        let unread_list = list.clone();
        fab_children.push(
            SmallFAB(
                Icon(Symbols::mark_chat_unread).size(Sp(24.0)),
                move || unread_list.animate_scroll_to_item(index, -80.0),
                FABConfig {
                    modifier: Modifier::new().key(stable_u64("timeline:unread-fab")),
                    container_color: fab_theme.secondary_container,
                    content_color: fab_theme.on_secondary_container,
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("jump_to_unread"))),
        );
    }
    let return_ids = derived.item_ids.clone();
    fab_children.push(ExtendedFAB(
        Some(
            Icon(if can_return {
                Symbols::keyboard_arrow_up
            } else {
                Symbols::keyboard_arrow_down
            })
            .size(Sp(24.0)),
        ),
        l10n::text(if can_return {
            "return_to_position"
        } else {
            "jump_to_bottom"
        }),
        move || {
            if let Some(position) = &return_to {
                let index = position
                    .item_id
                    .as_ref()
                    .and_then(|id| return_ids.iter().position(|item| item == id))
                    .map(|index| timeline_start + index)
                    .unwrap_or_else(|| {
                        position
                            .index
                            .min(fab_list.layout_info().total_items_count.saturating_sub(1))
                    });
                fab_list.animate_scroll_to_item(index, position.offset);
                return_position.set(None);
            } else {
                fab_list.animate_scroll_to_item(0, 0.0);
            }
        },
        FABConfig {
            container_color: fab_theme.primary_container,
            content_color: fab_theme.on_primary_container,
            ..Default::default()
        },
    ));
    let fab = AnimatedVisibility(
        message_count > 0 && show_jump_button(&layout, timeline_start),
        Column(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::END))
            .with_children(fab_children),
        AnimatedVisibilityConfig {
            key: "timeline:scroll-fab".into(),
            enter: EnterTransition::scale_in(0.0).and(EnterTransition::fade_in()),
            exit: ExitTransition::scale_out(0.0).and(ExitTransition::fade_out()),
            ..Default::default()
        },
    );
    if message_count == 0 && (store.timeline_loading.get() || store.timeline_error.get().is_some())
    {
        let state = if let Some(error) = store.timeline_error.get() {
            let retry = store.clone();
            let room = room_id.clone();
            Column(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                Text(error).color(theme().error),
                repose_material::material3::TextButton(
                    Modifier::new(),
                    move || retry.reload_room_timeline(&room),
                    Default::default(),
                    || Text(l10n::text("retry")),
                ),
            ))
        } else {
            CircularWavyProgressIndicator(None, Default::default())
        };
        layers.push(
            Box(Modifier::new()
                .fill_max_size()
                .absolute()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(state),
        );
    }
    if waiting_to_open_unread || jump.search.borrow().is_some() {
        let th = theme();
        layers.push(
            Row(Modifier::new()
                .fill_max_width()
                .absolute()
                .offset_top(Dp(12.0))
                .padding_values(crate::components::core::pad_hv(Dp(12.0), Dp::ZERO)))
            .child(
                Box(Modifier::new()
                    .clip_rounded(Dp(999.0))
                    .elevation(Dp(3.0))
                    .shadow(Dp(2.0), Dp(1.0))
                    .background(th.surface_container_low)
                    .padding_values(crate::components::core::pad_hv(Dp(12.0), Dp(8.0))))
                .child(
                    Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                        CircularWavyProgressIndicator(
                            None,
                            CircularWavyProgressIndicatorConfig {
                                size: Dp(16.0),
                                ..Default::default()
                            },
                        ),
                        Text(l10n::text(if waiting_to_open_unread {
                            "loading_unread"
                        } else if jump
                            .search
                            .borrow()
                            .as_ref()
                            .is_some_and(|search| search.day.is_none())
                        {
                            "loading_pinned"
                        } else {
                            "loading_jump_to_date"
                        }))
                        .type_style(th.typography.body_small),
                    )),
                ),
            ),
        );
    }
    if floating_date_enabled && let Some(epoch) = label_epoch {
        let click_epoch = visible_date.unwrap_or(epoch);
        let chip_click = {
            let date_open = date_open.clone();
            move || date_open.set(Some(click_epoch))
        };
        let chip = Box(Modifier::new()
            .clickable()
            .on_click(chip_click)
            .clip_rounded(Dp(999.0))
            .elevation(Dp(3.0))
            .shadow(Dp(2.0), Dp(1.0))
            .background(theme().colors.surface_container_low)
            .padding_values(repose_core::PaddingValues {
                left: Dp(10.0),
                right: Dp(10.0),
                top: Dp(6.0),
                bottom: Dp(6.0),
            }))
        .child(
            Text(format::format_timeline_date(
                epoch,
                &l10n::text("today"),
                &l10n::text("yesterday"),
            ))
            .type_style(theme().typography.body_small)
            .color(theme().colors.on_surface_variant),
        );
        let enter = AnimationSpec::tween(
            Duration::from_millis(120),
            repose_core::animation::Easing::FastOutSlowIn,
        );
        let exit = AnimationSpec::tween(
            Duration::from_millis(220),
            repose_core::animation::Easing::FastOutSlowIn,
        );
        layers.push(AnimatedVisibility(
            show_scroll_date.get(),
            Row(Modifier::new()
                .fill_max_width()
                .absolute()
                .offset_top(Dp(12.0))
                .justify_content(JustifyContent::CENTER))
            .child(chip),
            AnimatedVisibilityConfig {
                key: "timeline:floating-date".to_owned(),
                enter: repose_ui::anim_ext::fadeIn(enter).and(EnterTransition::ScaleIn {
                    initial: 0.92,
                    origin_x: 0.5,
                    origin_y: 0.5,
                    spec: Some(enter),
                }),
                exit: repose_ui::anim_ext::fadeOut(exit).and(ExitTransition::ScaleOut {
                    target: 0.96,
                    origin_x: 0.5,
                    origin_y: 0.5,
                    spec: Some(exit),
                }),
                ..Default::default()
            },
        ));
    }
    let pins = store.pinned_ids.get();
    let mut live_banner: Option<View> = None;
    let mut pinned_banner: Option<View> = None;
    let mut offline_banner: Option<View> = None;
    let header_modifier = Modifier::new()
        .fill_max_width()
        .gap(Dp(12.0))
        .align_items(AlignItems::CENTER)
        .clip_rounded(Dp(8.0))
        .padding_values(crate::components::core::pad_v(Dp(4.0)));
    let header_modifier = if store.protocol_capabilities().is_none() {
        header_modifier
            .indication(repose_material::ripple::default_ripple())
            .on_click(move || {
                info_title.push_route(Route::RoomInfo {
                    room_id: title_id.clone(),
                })
            })
    } else {
        header_modifier
    };
    let header_body = Row(header_modifier);
    let header_body = header_body.child((
        image,
        Column(Modifier::new().weight(1.0)).with_children(labels),
    ));
    let mut header = vec![TopAppBar(
        header_body,
        None,
        Some(icon_button(Symbols::arrow_back, move || back.pop_route())),
        {
            let mut actions = Vec::new();
            let active_call = call_state
                .value()
                .and_then(Result::ok)
                .and_then(|state| (*state).clone())
                .filter(|state| state.has_active_call);
            let member_count = room_profile.member_count;
            #[cfg(not(feature = "calls"))]
            let _ = &member_count;
            #[cfg(feature = "calls")]
            let protocol_calls = store.protocol_capabilities().is_none_or(|caps| caps.calls);
            #[cfg(feature = "calls")]
            if protocol_calls {
                if let Some(active) = &active_call {
                    let join_store = store.clone();
                    let voice_only = active.call_is_audio.unwrap_or(false);
                    actions.push(icon_button(Symbols::call_merge, move || {
                        join_store.join_call(voice_only)
                    }));
                } else {
                    let voice = action_state
                        .value()
                        .and_then(Result::ok)
                        .map(|state| state.voice_call.presentation);
                    let can_voice = is_dm
                        && member_count > 1
                        && voice.is_some_and(|presentation| {
                            presentation != sages_core::ActionPresentation::Hidden
                        });
                    let can_video = !is_dm || member_count > 1;
                    if can_voice && can_video {
                        let menu_state = remember_with_key(
                            format!("timeline:call-menu:{room_id}"),
                            repose_material::material3::MenuState::new,
                        );
                        let voice_store = store.clone();
                        let video_store = store.clone();
                        let mut voice_item = repose_material::material3::DropdownMenuItem::new(
                            l10n::text("voice_call"),
                            move || voice_store.start_voice_call(),
                        )
                        .leading_icon(Icon(Symbols::call).size(Sp(24.0)));
                        if voice != Some(sages_core::ActionPresentation::Enabled) {
                            voice_item = voice_item.disabled();
                        }
                        let entries = vec![
                            repose_material::material3::DropdownMenuEntry::Item(voice_item),
                            repose_material::material3::DropdownMenuEntry::Item(
                                repose_material::material3::DropdownMenuItem::new(
                                    l10n::text("video_call"),
                                    move || video_store.start_call(),
                                )
                                .leading_icon(Icon(Symbols::videocam).size(Sp(24.0))),
                            ),
                        ];
                        let open_menu = menu_state.clone();
                        actions.push(repose_material::material3::DropdownMenu(
                            menu_state,
                            Modifier::new(),
                            IconButton(
                                Icon(Symbols::call).size(Sp(24.0)),
                                move || open_menu.open(),
                                IconButtonConfig::default(),
                            ),
                            entries,
                            Default::default(),
                        ));
                    } else if can_voice {
                        let presentation = voice.unwrap_or(sages_core::ActionPresentation::Enabled);
                        let voice_store = store.clone();
                        actions.push(IconButton(
                            Icon(Symbols::call).size(Sp(24.0)),
                            move || voice_store.start_voice_call(),
                            IconButtonConfig {
                                enabled: presentation == sages_core::ActionPresentation::Enabled,
                                ..Default::default()
                            },
                        ));
                    } else if can_video {
                        actions.push(icon_button(Symbols::videocam, {
                            let store = store.clone();
                            move || store.start_call()
                        }));
                    }
                }
            }
            actions.push(icon_button(Symbols::search, move || {
                search.open_room_search(search_id.clone())
            }));
            actions
        },
        TopAppBarConfig {
            colors: super::layout::screen_app_bar_colors(),
            ..Default::default()
        },
    )];
    let live_shares: Vec<_> = store
        .live_location
        .get()
        .into_iter()
        .filter(|share| share.is_live)
        .collect();
    if !live_shares.is_empty() {
        let th = theme();
        let name = live_shares
            .first()
            .map(|share| {
                sender_profiles
                    .get(&share.user_id)
                    .and_then(|(display_name, _)| display_name.clone())
                    .filter(|display_name| !display_name.trim().is_empty())
                    .unwrap_or_else(|| format::format_display_name(&share.user_id))
            })
            .unwrap_or_default();
        let label = live_location_label(live_shares.len(), &name);
        let mut avatars: Vec<View> = Vec::new();
        for (index, share) in live_shares.iter().take(3).enumerate() {
            let avatar_url = sender_profiles
                .get(&share.user_id)
                .and_then(|(_, avatar_url)| avatar_url.clone());
            avatars.push(
                Box(Modifier::new().offset_left(Dp(-8.0 * index as f32))).child(
                    crate::components::avatar::palette_avatar(
                        &store,
                        &share.user_id,
                        avatar_url.as_deref(),
                        Dp(24.0),
                        &share.user_id,
                    ),
                ),
            );
        }
        let me_sharing = store
            .active_account
            .get()
            .is_some_and(|me| live_shares.iter().any(|share| share.user_id == me));
        let show_foreground_warning =
            cfg!(target_family = "wasm") && me_sharing && store.app_in_background.get();
        live_banner = Some(
            Row(Modifier::new()
                .fill_max_width()
                .background(th.colors.surface_container_low)
                .padding_values(crate::components::core::pad_hv(
                    crate::theme::spacing::LG,
                    crate::theme::spacing::SM,
                ))
                .gap(crate::theme::spacing::SM)
                .align_items(AlignItems::CENTER))
            .child((
                Icon(Symbols::place)
                    .size(Sp(24.0))
                    .color(th.colors.on_secondary_container),
                Row(Modifier::new()).with_children(avatars),
                Column(Modifier::new().weight(1.0)).child({
                    let mut lines = vec![
                        Text(label)
                            .type_style(th.typography.body_small)
                            .color(th.colors.on_secondary_container)
                            .max_lines(2)
                            .overflow_ellipsize(),
                    ];
                    if show_foreground_warning {
                        lines.push(
                            Text(l10n::text("live_location_web_foreground_desc"))
                                .type_style(th.typography.label_small)
                                .color(th.error),
                        );
                    }
                    lines
                }),
                {
                    let mut actions: Vec<View> = Vec::new();
                    if me_sharing {
                        let stop_store = store.clone();
                        let stop_room = room_id.clone();
                        actions.push(
                            icon_button(Symbols::stop_filled, move || {
                                stop_store.stop_live_location(stop_room.clone())
                            })
                            .semantics(Semantics::new(Role::Button).with_label(l10n::text("stop"))),
                        );
                    }
                    let map_store = store.clone();
                    actions.push(
                        icon_button(Symbols::map, move || {
                            map_store.live_location_sheet_open.set(true)
                        })
                        .semantics(Semantics::new(Role::Button).with_label(l10n::text("view"))),
                    );
                    actions
                },
            )),
        );
    }
    let can_unpin = store
        .chat_permissions
        .get()
        .as_ref()
        .is_some_and(|permissions| {
            permissions.pin.presentation == sages_core::ActionPresentation::Enabled
        });
    let pin_index = remember_with_key(format!("timeline:pin-index:{room_id}"), || {
        signal(None::<usize>)
    });
    if pins.is_empty() {
        pin_index.set(None);
    } else if pin_index.get().is_none() {
        pin_index.set(Some(pins.len() - 1));
    }
    let active_pin = pin_index
        .get()
        .unwrap_or_else(|| pins.len().saturating_sub(1))
        .min(pins.len().saturating_sub(1));
    let pin_state = remember_with_key("room:pins", || {
        repose_material::material3::SheetState::new(Dp(280.0))
    });
    sync_sheet_request(&pin_state, store.pinned_open.get(), || {
        store.pinned_open.set(false)
    });
    let details = store.pinned_details.get();
    let th = theme();
    if let Some(id) = pins.get(active_pin) {
        let id = id.clone();
        let pinned = details.get(&id).and_then(Option::as_ref);
        let jump = store.clone();
        let room = room_id.clone();
        let show_all = store.clone();
        let visible_pins = pins.len().min(3);
        let first_visible_pin = pins.len().saturating_sub(3);
        let shown_pins = if active_pin >= first_visible_pin {
            visible_pins
        } else {
            visible_pins.min(active_pin + 1)
        };
        let indicators = Column(Modifier::new().gap(Dp(2.0))).with_children(
            (first_visible_pin..pins.len())
                .map(|index| {
                    let select = pin_index.clone();
                    Box(Modifier::new()
                        .width(Dp(6.0))
                        .height(Dp(if index == active_pin { 18.0 } else { 8.0 }))
                        .on_click(move || select.set(Some(index))))
                    .child(Box(Modifier::new()
                        .width(Dp(2.0))
                        .fill_max_height()
                        .clip_rounded(Dp(1.0))
                        .background(
                            if index == active_pin || index - first_visible_pin < shown_pins {
                                th.primary
                            } else {
                                th.outline_variant
                            },
                        )))
                })
                .collect(),
        );
        pinned_banner = Some(
            Row(Modifier::new()
                .fill_max_width()
                .padding_values(crate::components::core::pad_h(Dp(16.0)))
                .gap(Dp(8.0))
                .align_items(AlignItems::CENTER)
                .clickable()
                .on_click(move || jump.focus_room_event(&room, Some(id.clone()))))
            .child((
                indicators,
                Icon(Symbols::push_pin_filled)
                    .size(Sp(18.0))
                    .color(th.primary),
                Column(
                    Modifier::new()
                        .weight(1.0)
                        .padding_values(crate::components::core::pad_v(Dp(8.0))),
                )
                .child((
                    (pins.len() > 1)
                        .then(|| {
                            Text(format!("{}/{}", active_pin + 1, pins.len()))
                                .type_style(th.typography.label_small)
                                .color(th.primary)
                        })
                        .unwrap_or_else(|| Box(Modifier::new())),
                    Text(
                        pinned
                            .map(sender_label)
                            .unwrap_or_else(|| l10n::text("pinned_message")),
                    )
                    .type_style(th.typography.label_small)
                    .color(th.primary)
                    .single_line()
                    .overflow_ellipsize(),
                    Text(
                        pinned
                            .map(format::display_preview_compact)
                            .unwrap_or_default(),
                    )
                    .type_style(th.typography.body_small)
                    .single_line()
                    .overflow_ellipsize(),
                )),
                repose_material::material3::TextButton(
                    Modifier::new(),
                    move || show_all.pinned_open.set(true),
                    Default::default(),
                    || Text(l10n::text("view_all")),
                ),
            )),
        );
    }
    let mut pin_rows = vec![
        Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            Icon(Symbols::push_pin_filled).color(th.primary),
            Text(l10n::text("pinned_messages"))
                .type_style(th.typography.title_medium)
                .font_weight(FontWeight::BOLD)
                .modifier(Modifier::new().weight(1.0)),
            Text(pins.len().to_string())
                .type_style(th.typography.label_medium)
                .color(th.on_surface_variant),
        )),
    ];
    if store.pinned_open.get() {
        for id in pins.iter().rev() {
            let id = id.clone();
            let event = details.get(&id).and_then(Option::as_ref);
            let jump = store.clone();
            let room = room_id.clone();
            let jump_id = id.clone();
            let forward = store.clone();
            let forward_room = room_id.clone();
            let unpin = store.clone();
            let unpin_room = room_id.clone();
            let unpin_id = id.clone();
            let unpin_action = can_unpin
                .then(|| {
                    icon_button(Symbols::close, move || {
                        let _ = unpin.commands.send(Command::PinEvent {
                            room_id: unpin_room.clone(),
                            event_id: unpin_id.clone(),
                            pin: false,
                        });
                    })
                })
                .unwrap_or_else(|| Box(Modifier::new()));
            pin_rows.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .clip_rounded(Dp(12.0))
                    .background(th.surface_container_low)
                    .padding(Dp(8.0))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    Icon(Symbols::push_pin_filled)
                        .size(Sp(18.0))
                        .color(th.primary),
                    Column(Modifier::new().weight(1.0).clickable().on_click(move || {
                        jump.pinned_open.set(false);
                        jump.focus_room_event(&room, Some(jump_id.clone()));
                    }))
                    .with_children({
                        let mut rows: Vec<View> = Vec::new();
                        rows.push(
                            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER))
                                .child((
                                    Text(
                                        event
                                            .map(sender_label)
                                            .unwrap_or_else(|| l10n::text("pinned_message")),
                                    )
                                    .type_style(th.typography.label_medium)
                                    .color(th.primary)
                                    .single_line()
                                    .overflow_ellipsize()
                                    .modifier(Modifier::new().weight(1.0)),
                                    event
                                        .map(|ev| {
                                            Text(format::format_pinned_timestamp(
                                                ev.timestamp_ms,
                                                false,
                                            ))
                                            .type_style(th.typography.label_small)
                                            .color(th.on_surface_variant)
                                        })
                                        .unwrap_or_else(|| Box(Modifier::new())),
                                )),
                        );
                        rows.push(
                            Text(
                                event
                                    .map(format::display_preview_compact)
                                    .unwrap_or_else(|| {
                                        l10n::text("tap_to_jump_to_the_message_in_the_timeline")
                                    }),
                            )
                            .type_style(th.typography.body_medium)
                            .max_lines(2)
                            .overflow_ellipsize(),
                        );
                        if let Some(ev) = event
                            && !ev.reactions.is_empty()
                        {
                            let react = store.clone();
                            let (room, id) = (room_id.clone(), ev.event_id.clone());
                            if let Some(chips) = crate::components::reactions::reaction_chips_row(
                                store.clone(),
                                ev,
                                false,
                                Some(6),
                                Rc::new(move |key| react.react(&room, &id, None, key)),
                            ) {
                                rows.push(chips);
                            }
                        }
                        rows
                    }),
                    icon_button(Symbols::forward, move || {
                        forward.pinned_open.set(false);
                        forward.push_route(Route::ForwardPicker {
                            room_id: forward_room.clone(),
                            event_ids: vec![id.clone()],
                        });
                    }),
                    unpin_action,
                )),
            );
        }
    }
    if pins.is_empty() {
        pin_rows.push(
            Box(Modifier::new().fill_max_width().padding(Dp(24.0))).child(
                Text(l10n::text("no_pinned_messages"))
                    .type_style(th.typography.body_medium)
                    .color(th.on_surface_variant),
            ),
        );
    }
    let pins_content = scroll_sheet_content(
        &pin_state,
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .gap(Dp(8.0)),
        )
        .with_children(pin_rows),
    );
    let pins_sheet = repose_material::material3::ModalBottomSheet(
        pin_state,
        Modifier::new(),
        pins_content,
        Default::default(),
    );

    let live_location_state = remember_with_key(
        "room:live-location",
        repose_material::material3::SheetState::modal,
    );
    sync_sheet_request(
        &live_location_state,
        store.live_location_sheet_open.get(),
        || {
            store.live_location_sheet_open.set(false);
        },
    );
    let live_location_content = crate::components::live_location::live_location_sheet(
        store.clone(),
        &room_id,
        &live_location_state,
    );
    let live_location_sheet = repose_material::material3::ModalBottomSheet(
        live_location_state,
        Modifier::new(),
        live_location_content,
        Default::default(),
    );

    offline_banner = Some(AnimatedVisibility(
        store.offline_banner.get().is_some(),
        Box(Modifier::new()
            .fill_max_width()
            .background(th.error_container)
            .padding(Dp(8.0)))
        .child(Text(l10n::text("offline_queued")).color(th.on_error_container)),
        AnimatedVisibilityConfig {
            key: "timeline:offline-banner".to_owned(),
            enter: EnterTransition::expand_vertically().and(EnterTransition::fade_in()),
            exit: ExitTransition::shrink_vertically().and(ExitTransition::fade_out()),
            ..Default::default()
        },
    ));
    let mut upgrade_banner: Option<View> = None;
    let upgrade_successor = upgrade_links
        .value()
        .and_then(|result| result.ok())
        .and_then(|links| (*links).clone())
        .and_then(|links| links.successor);
    if let Some(successor) = upgrade_successor {
        let th = theme();
        let title = l10n::text("this_room_has_been_upgraded");
        let reason = successor.reason.clone().filter(|reason| {
            !reason
                .trim()
                .trim_end_matches('.')
                .eq_ignore_ascii_case(title.trim().trim_end_matches('.'))
        });
        let mut lines = vec![
            Text(title)
                .type_style(th.typography.body_medium)
                .color(th.on_primary_container),
        ];
        if let Some(reason) = reason {
            lines.push(
                Text(reason)
                    .type_style(th.typography.body_small)
                    .color(th.on_primary_container.with_alpha_f32(0.7)),
            );
        }
        let successor_id = successor.room_id.clone();
        let navigate_store = store.clone();
        upgrade_banner = Some(
            Row(Modifier::new()
                .fill_max_width()
                .background(th.primary_container)
                .padding(Dp(12.0))
                .gap(Dp(8.0))
                .align_items(AlignItems::CENTER))
            .child((
                Icon(Symbols::upgrade)
                    .size(Sp(24.0))
                    .color(th.on_primary_container),
                Column(Modifier::new().weight(1.0)).with_children(lines),
                repose_material::material3::TextButton(
                    Modifier::new(),
                    move || navigate_store.open_room(&successor_id, None),
                    Default::default(),
                    || {
                        Row(Modifier::new().align_items(AlignItems::CENTER)).child((
                            Text(l10n::text("go_to_new_room")),
                            Icon(Symbols::arrow_forward).size(Sp(16.0)),
                        ))
                    },
                ),
            )),
        );
    }
    let content_header: Vec<View> = [pinned_banner, offline_banner, upgrade_banner, live_banner]
        .into_iter()
        .flatten()
        .collect();

    let (composer, selection_dialog) = if store.message_selection.get() {
        let (top, bottom, dialog) = selected_message_bars(&store, &room_id, &copy_messages, true);
        header = vec![top];
        (bottom, dialog)
    } else {
        (
            Box(Modifier::new()
                .fill_max_width()
                .drop_target::<DroppedFiles>({
                    let drop_store = store.clone();
                    move |_event, files| {
                        if let Some(file) = files.files.first()
                            && let Some(path) = &file.path
                            && let Some(att) = crate::store::attachment_from_path(path)
                        {
                            drop_store.add_attachment(att);
                        }
                        true
                    }
                }))
            .child(crate::components::composer::composer(
                store.clone(),
                room_id,
                None,
            )),
            Box(Modifier::new()),
        )
    };
    let column = repose_material::material3::Scaffold(
        move |padding| {
            let header_views = content_header.clone();
            super::layout::screen_content(
                padding,
                true,
                Column(Modifier::new().fill_max_size()).child((
                    Column(Modifier::new().fill_max_width()).with_children(header_views),
                    Box(Modifier::new().fill_max_width().weight(1.0)).child(
                        ZStack(Modifier::new().fill_max_size().clip_to_bounds())
                            .with_children(layers.clone()),
                    ),
                )),
            )
        },
        repose_material::material3::ScaffoldConfig {
            content_insets_sides: repose_material::material3::WindowInsetsSides::TOP,
            container_color: theme().surface_container,
            content_color: theme().on_surface,
            top_bar: Some(super::layout::rows(header)),
            bottom_bar: Some(composer),
            floating_action_button: Some(fab),
            ..Default::default()
        },
    );

    ZStack(Modifier::new().fill_max_size()).with_children(vec![
        column,
        selection_dialog,
        schedule_overlay,
        message_action_sheet(store.clone(), actions_state),
        crate::components::scheduled::message_schedule_overlay(&store),
        message_info_sheet(store.clone()),
        room_member_sheet(store.clone()),
        pins_sheet,
        live_location_sheet,
        date_dialog,
        super::search::room_search_sheet(
            store.clone(),
            &store.active_room.get().unwrap_or_default(),
        ),
        crate::components::poll::poll_editor_sheet(
            store.clone(),
            &store.active_room.get().unwrap_or_default(),
        ),
        read_receipts_sheet(store.clone(), receipts_state),
        report_content_dialog(store.clone(), report_state),
        crate::components::image_viewer::image_viewer(store.clone(), viewer_events),
        crate::components::sticker_picker::sticker_picker(
            store.clone(),
            sticker_state,
            store.active_room.get().unwrap_or_default(),
            None,
        ),
        crate::components::composer::attachment_sheet(
            store.clone(),
            None,
            crate::components::composer::attachment_sheet_state(
                &store.active_room.get().unwrap_or_default(),
                None,
            ),
        ),
        crate::components::location_picker::location_picker(
            store.clone(),
            &store.active_room.get().unwrap_or_default(),
        ),
        crate::components::location_map::location_viewer(
            store.clone(),
            &store.active_room.get().unwrap_or_default(),
        ),
        crate::components::avatar::avatar_viewer_overlay(store.clone()),
    ])
}
