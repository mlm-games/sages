use crate::settings::*;

trait Choice {
    fn index(&self) -> usize;
    fn select(&mut self, index: usize);
}

macro_rules! choices {
    ($($t:ident: [$($variant:ident),+]);+ $(;)?) => {$(
        impl Choice for $t {
            fn index(&self) -> usize { *self as usize }
            fn select(&mut self, index: usize) {
                if let Some(value) = [$(Self::$variant),+].get(index) { *self = *value; }
            }
        }
    )+};
}
choices! {
    ThemeMode: [System, Light, Dark]; AppFontFamily: [System, GoogleSansFlex];
    AppLanguage: [System, English, Spanish, Arabic, Czech, German, Greek, Persian, Finnish, French, Croatian, Hungarian, Indonesian, Italian, Hebrew, Japanese, Korean, Dutch, Polish, Portuguese, Russian, Swedish, Turkish, Ukrainian, Vietnamese, ChineseSimplified, ChineseTraditional];
    HideInRoomsMode: [Never, PublicRooms, NonDMs, Always];
    RoomSwipeAction: [MarkRead, MarkUnread, Nothing, ToggleUnread]; MessageSwipeAction: [Reply, React, Pin, Copy, Nothing];
    MessageDoubleTapAction: [React, Reply, Pin, Copy, Nothing]; MessageRightClickAction: [Menu, Copy, Reply, Pin, Nothing];
    AutoMarkReadTrigger: [OnSend, WhileOpen, OnRoomClose, Never]; LinkPreviewsMode: [On, UnencryptedOnly, Off];
    PresenceMode: [Online, Offline, Unavailable]; MediaPreviewsMode: [On, Private, Off];
    ThreadUnreadIndicator: [Off, Dot, Count];
}
macro_rules! fields {
    ($s:expr, $id:expr, $($name:ident),+ $(,)?) => {match $id {
        $(stringify!($name) => Some(&mut $s.$name),)+ _ => None,
    }};
}
fn choice<'a>(s: &'a mut Settings, id: &str) -> Option<&'a mut dyn Choice> {
    fields!(
        s,
        id,
        theme_mode,
        language,
        app_font,
        compact_public_room_membership_events,
        compact_public_room_profile_change_events,
        compact_public_room_topic_events,
        compact_public_room_redacted_events,
        compact_public_room_room_name_events,
        compact_public_room_room_avatar_events,
        compact_public_room_room_encryption_events,
        compact_public_room_room_pinned_events,
        compact_public_room_room_power_levels_events,
        compact_public_room_room_canonical_alias_events,
        compact_public_room_join_rules_events,
        compact_public_room_history_visibility_events,
        compact_public_room_guest_access_events,
        compact_public_room_server_acl_events,
        compact_public_room_tombstone_events,
        compact_public_room_space_child_events,
        compact_public_room_other_state_events,
        swipe_right_action,
        swipe_left_action,
        message_swipe_right_action,
        message_swipe_left_action,
        message_double_tap_action,
        message_right_click_action,
        auto_mark_read_trigger,
        link_previews,
        presence,
        media_previews,
        thread_unread_indicator
    )
}
pub(super) fn index(s: &mut Settings, id: &str) -> usize {
    if id == "ui_scale_index" {
        s.ui_scale_index as usize
    } else {
        choice(s, id).map_or(0, |c| c.index())
    }
}
pub(super) fn select(s: &mut Settings, id: &str, index: usize) {
    if id == "ui_scale_index" {
        s.ui_scale_index = index as i64;
    } else if let Some(c) = choice(s, id) {
        c.select(index);
    }
}
pub(super) fn networks<'a>(s: &'a mut Settings, id: &str) -> Option<&'a mut Vec<String>> {
    fields!(
        s,
        id,
        auto_download_audio,
        auto_download_documents,
        auto_download_photos,
        auto_download_video
    )
}
pub(super) fn visible(s: &Settings, row: &SettingRow) -> bool {
    match row.depends_on {
        None => true,
        Some((id, None)) => s.bool_field(id).unwrap_or(false),
        Some(("app_font", Some("GoogleSansFlex"))) => s.app_font == AppFontFamily::GoogleSansFlex,
        Some(("message_double_tap_action", Some("React"))) => {
            s.message_double_tap_action == MessageDoubleTapAction::React
        }
        _ => false,
    }
}
pub(super) fn text_value(s: &Settings, id: &str) -> String {
    match id {
        "quiet_hours_start_minutes" | "quiet_hours_end_minutes" => {
            let n = if id == "quiet_hours_start_minutes" {
                s.quiet_hours_start_minutes
            } else {
                s.quiet_hours_end_minutes
            };
            format!("{:02}:{:02}", n / 60, n % 60)
        }
        "message_double_tap_reaction" => s.message_double_tap_reaction.clone(),
        "status_message" => s.status_message.clone(),
        "proxy_url" => s.proxy_url.clone(),
        "element_call_url" => s.element_call_url.clone(),
        _ => String::new(),
    }
}
pub(super) fn set_text(s: &mut Settings, id: &str, value: String) -> bool {
    match id {
        "quiet_hours_start_minutes" | "quiet_hours_end_minutes" => {
            let Ok(time) = chrono::NaiveTime::parse_from_str(&value, "%H:%M") else {
                return false;
            };
            use chrono::Timelike;
            let n = i64::from(time.hour() * 60 + time.minute());
            if id == "quiet_hours_start_minutes" {
                s.quiet_hours_start_minutes = n
            } else {
                s.quiet_hours_end_minutes = n
            }
        }
        "message_double_tap_reaction" => s.message_double_tap_reaction = value,
        "status_message" => s.status_message = value,
        "proxy_url" => s.proxy_url = value,
        "element_call_url" => s.element_call_url = value,
        _ => return false,
    }
    true
}
