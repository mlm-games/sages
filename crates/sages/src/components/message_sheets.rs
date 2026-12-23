use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::sheets::{scroll_sheet_content, sync_sheet_request};
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    AlertDialog, AlertDialogConfig, BottomSheetConfig, Button, ButtonColors, ButtonConfig,
    CircularProgressIndicator, CircularProgressIndicatorConfig, CircularWavyProgressIndicator,
    CircularWavyProgressIndicatorConfig, ClickableSurface, DialogProperties, DialogState,
    HorizontalDivider, ListItem, ListItemColors, ListItemConfig, ModalBottomSheet,
    OutlinedTextField, OutlinedTextFieldConfig, SheetAnchor, SheetState, Surface, SurfaceConfig,
    TextButton,
};
use repose_ui::anim_ext::{AnimatedVisibility, AnimatedVisibilityConfig};
use repose_ui::scroll::HorizontalScrollArea;
use repose_ui::*;

use sages_core::{MessageEvent, SendState};

use crate::components::avatar::avatar;
use crate::components::core::{pad_hv, pad_v};
use crate::components::format;
use crate::components::message_menu::{parse_message_menu_order, parse_quick_reactions};
use crate::components::scheduled;
use crate::l10n;
use crate::store::{Command, Route, Store};
use crate::symbols::Symbols;
use crate::theme;

#[derive(Clone)]
pub struct RoomMemberTarget {
    pub room_id: String,
    pub user_id: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub membership: String,
}

impl RoomMemberTarget {
    pub fn new(
        room_id: impl Into<String>,
        user_id: impl Into<String>,
        name: Option<String>,
        avatar_url: Option<String>,
        membership: impl Into<String>,
    ) -> Self {
        Self {
            room_id: room_id.into(),
            user_id: user_id.into(),
            name,
            avatar_url,
            membership: membership.into(),
        }
    }

    pub fn is_banned(&self) -> bool {
        self.membership.eq_ignore_ascii_case("ban")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModerationAction {
    Kick,
    Ban,
    Unban,
    Ignore,
}

impl ModerationAction {
    fn success_key(self) -> &'static str {
        match self {
            Self::Kick => "user_kicked",
            Self::Ban => "user_banned",
            Self::Unban => "user_unbanned",
            Self::Ignore => "user_ignored",
        }
    }

    fn error_key(self) -> &'static str {
        match self {
            Self::Kick => "failed_to_kick_user",
            Self::Ban => "failed_to_ban_user",
            Self::Unban => "failed_to_unban_user",
            Self::Ignore => "failed_to_ignore_user",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Kick => "kick_user_from_this_room",
            Self::Ban => "ban_from_room",
            Self::Unban => "unban_user",
            Self::Ignore => "ignore_user",
        }
    }
}

struct MemberActionHandles {
    pending_dm: Rc<crate::request::Request<String>>,
    pending_edit: Rc<crate::request::Request<()>>,
    pending_kind: Rc<Signal<Option<ModerationAction>>>,
    error: Rc<Signal<Option<String>>>,
}

fn member_action_handles(key: &str) -> MemberActionHandles {
    MemberActionHandles {
        pending_dm: remember_with_key(format!("{key}:dm"), crate::request::Request::<String>::new),
        pending_edit: remember_with_key(format!("{key}:edit"), crate::request::Request::<()>::new),
        pending_kind: remember_with_key(format!("{key}:kind"), || signal(None::<ModerationAction>)),
        error: remember_with_key(format!("{key}:error"), || signal(None::<String>)),
    }
}

fn poll_member_action(
    store: &Rc<Store>,
    handles: &MemberActionHandles,
    on_done: Option<&Rc<dyn Fn()>>,
) {
    if let Some(result) = handles.pending_dm.take() {
        match result {
            Ok(room) => {
                store.clear_room_member();
                store.open_room(&room, None);
            }
            Err(message) => handles
                .error
                .set(Some(crate::components::core::user_message(
                    &message,
                    Some("failed_to_start_conversation"),
                ))),
        }
    }
    if let Some(result) = handles.pending_edit.take() {
        let kind = handles.pending_kind.get();
        match result {
            Ok(_) => {
                if let Some(kind) = kind {
                    crate::app::show_snackbar(l10n::text(kind.success_key()));
                }
                if let Some(done) = on_done {
                    done();
                } else {
                    store.clear_room_member();
                }
            }
            Err(message) => {
                let shown = crate::components::core::user_message(
                    &message,
                    kind.map(|kind| kind.error_key()),
                );
                crate::app::show_snackbar(shown.clone());
                handles.error.set(Some(shown));
            }
        }
        handles.pending_kind.set(None);
    }
}

pub(crate) fn poll_member_action_key(store: &Rc<Store>, key: &str, on_done: Option<&Rc<dyn Fn()>>) {
    let handles = member_action_handles(key);
    poll_member_action(store, &handles, on_done);
}

pub(crate) fn clear_member_action_requests(key: &str) {
    remember_with_key(format!("{key}:dm"), crate::request::Request::<String>::new).clear();
    remember_with_key(format!("{key}:edit"), crate::request::Request::<()>::new).clear();
    remember_with_key(format!("{key}:error"), || signal(None::<String>)).set(None);
    remember_with_key(format!("{key}:reason"), || signal(String::new())).set(String::new());
    remember_with_key(format!("{key}:kind"), || signal(None::<ModerationAction>)).set(None);
    remember_with_key(format!("{key}:action"), || signal(None::<ModerationAction>)).set(None);
    remember_with_key(format!("{key}:devices-open"), || signal(false)).set(false);
    remember_with_key(format!("{key}:devices-started"), || Cell::new(false)).set(false);
    remember_with_key(format!("{key}:moderation-dialog"), DialogState::new).dismiss();
}

pub fn room_member_sheet(store: Rc<Store>) -> View {
    let state = remember_with_key("room:member-sheet", || SheetState::new(Dp(320.0)));
    let member = store.room_member_target.get();
    let last_target = remember_with_key("room:member-sheet:last-target", || {
        RefCell::new(None::<String>)
    });
    let target_key = member
        .as_ref()
        .map(|target| format!("room:member:{}:{}", target.room_id, target.user_id));
    if let Some(target_key) = &target_key {
        if last_target.borrow().as_deref() != Some(target_key.as_str()) {
            let previous = last_target.borrow().clone();
            if let Some(previous) = previous {
                clear_member_action_requests(&previous);
            }
            *last_target.borrow_mut() = Some(target_key.clone());
        }
    }
    let active_key = target_key.or_else(|| last_target.borrow().clone());
    if let Some(active_key) = &active_key {
        poll_member_action_key(&store, active_key, None);
    }
    let details_ready = remember_with_key("room:member-sheet:details-ready", || Cell::new(false));
    if member.is_none() {
        details_ready.set(false);
    } else if state.current_anchor() == SheetAnchor::Expanded {
        details_ready.set(true);
    }
    sync_sheet_request(&state, member.is_some(), || store.clear_room_member());
    let ready = details_ready.get();
    let banner_shown = remember_with_key("room:member-sheet:banner", || Cell::new(false));
    banner_shown.set(false);
    let content = member.map_or_else(
        || Box(Modifier::new()),
        |member| room_member_body(store, member, ready, None, Some(banner_shown.clone())),
    );
    let content = scroll_sheet_content(&state, content);
    let mut config = BottomSheetConfig::default();
    let content = if banner_shown.get() {
        config.show_drag_handle = false;
        ZStack(Modifier::new().fill_max_width()).child((content, sheet_grabber()))
    } else {
        content
    };
    ModalBottomSheet(state, Modifier::new(), content, config)
}

pub(crate) fn room_member_body(
    store: Rc<Store>,
    member: RoomMemberTarget,
    details_ready: bool,
    on_done: Option<Rc<dyn Fn()>>,
    banner_shown: Option<Rc<Cell<bool>>>,
) -> View {
    use sages_core::ActionPresentation;
    let key = format!("room:member:{}:{}", member.room_id, member.user_id);
    let permissions = remember_with_key(
        format!("{key}:permissions"),
        crate::request::Request::<sages_core::MemberActionState>::new,
    );
    let started = remember_with_key(format!("{key}:started"), || Cell::new(false));
    let profile = remember_with_key(
        format!("{key}:profile"),
        crate::request::Request::<sages_core::ProfileCard>::new,
    );
    let shared = remember_with_key(
        format!("{key}:shared"),
        crate::request::Request::<sages_core::MutualRooms>::new,
    );
    let room_profile = remember_with_key(
        format!("{key}:room-profile"),
        crate::request::Request::<Option<sages_core::RoomProfile>>::new,
    );
    let partner_verified = remember_with_key(
        format!("{key}:partner-verified"),
        crate::request::Request::<bool>::new,
    );
    if !started.replace(true) {
        let (room, user) = (member.room_id.clone(), member.user_id.clone());
        permissions.start(&store, move |client| async move {
            client.member_action_state(room, user).await
        });
        let user = member.user_id.clone();
        profile.start(&store, move |client| async move {
            client.profile_card(user).await
        });
        let user = member.user_id.clone();
        shared.start(&store, move |client| async move {
            client.mutual_rooms(user).await
        });
        let room = member.room_id.clone();
        room_profile.start(&store, move |client| async move {
            client.room_profile(room).await
        });
        let user = member.user_id.clone();
        partner_verified.start(&store, move |client| async move {
            Ok(client.is_user_verified(user).await)
        });
    }
    let action_handles = member_action_handles(&key);
    let pending_dm = action_handles.pending_dm.clone();
    let pending_edit = action_handles.pending_edit.clone();
    let pending_kind = action_handles.pending_kind.clone();
    let action = remember_with_key(format!("{key}:action"), || signal(None::<ModerationAction>));
    let moderation_dialog = remember_with_key(format!("{key}:moderation-dialog"), DialogState::new);
    let reason = remember_with_key(format!("{key}:reason"), || signal(String::new()));
    let error = action_handles.error.clone();
    let devices = remember_with_key(
        format!("{key}:devices"),
        crate::request::Request::<Vec<sages_core::DeviceSummary>>::new,
    );
    let show_devices = remember_with_key(format!("{key}:devices-open"), || signal(false));
    let devices_started = remember_with_key(format!("{key}:devices-started"), || Cell::new(false));
    if !show_devices.get() {
        devices_started.set(false);
    } else if !devices_started.replace(true) {
        let user = member.user_id.clone();
        devices.start(&store, move |client| async move {
            client.user_devices(user).await
        });
    }
    poll_member_action(&store, &action_handles, on_done.as_ref());
    let th = theme();
    let name = member
        .name
        .clone()
        .unwrap_or_else(|| format::format_display_name(&member.user_id));
    let copy = member.user_id.clone();
    let member_name = name.clone();
    let profile = profile.value().and_then(Result::ok).unwrap_or_default();
    let pronouns = (!profile.pronouns.is_empty())
        .then(|| profile.pronouns.join(", "))
        .filter(|text| !text.trim().is_empty());
    let bio = profile.bio.clone().filter(|text| !text.trim().is_empty());
    let bio_html = profile
        .bio_html
        .clone()
        .filter(|html| !html.trim().is_empty());
    let member_state = permissions.value().and_then(Result::ok);
    let status_line = {
        let nonblank = |value: Option<String>| value.filter(|text| !text.trim().is_empty());
        let emoji = nonblank(profile.status_emoji.clone()).or_else(|| {
            nonblank(
                member_state
                    .as_ref()
                    .and_then(|state| state.status_emoji.clone()),
            )
        });
        let text = nonblank(profile.status_text.clone()).or_else(|| {
            nonblank(
                member_state
                    .as_ref()
                    .and_then(|state| state.status_text.clone()),
            )
        });
        [emoji, text]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let in_call = member_state
        .as_ref()
        .and_then(|state| state.call_joined_ts_ms)
        .is_some();
    let shared_count = shared
        .value()
        .and_then(Result::ok)
        .map_or(0, |rooms| rooms.count);
    let details = |id: &str, visible: bool, view| {
        AnimatedVisibility(
            visible,
            view,
            AnimatedVisibilityConfig::with_key(format!("{key}:{id}")),
        )
    };
    let avatar_store = store.clone();
    let avatar_url = member.avatar_url.clone();
    let avatar_name = name.clone();
    let seed_tint = profile
        .color_scheme
        .as_ref()
        .map(|scheme| Color::from_hex(&scheme.color));
    let header_tint = match (seed_tint, profile.banner_url.as_deref()) {
        (Some(seed), None) => Modifier::new().background_brush(LinearGradient::vertical(
            seed.with_alpha_f32(0.22),
            Color::TRANSPARENT,
        )),
        _ => Modifier::new(),
    };
    let mut rows = vec![
        Row(header_tint
            .fill_max_width()
            .padding(Dp(16.0))
            .gap(Dp(12.0))
            .align_items(AlignItems::CENTER))
        .child((
            Box(Modifier::new().on_click(move || {
                if let Some(url) = &avatar_url {
                    avatar_store
                        .avatar_viewer
                        .set(Some((url.clone(), avatar_name.clone())));
                }
            }))
            .child(crate::components::avatar::palette_avatar(
                &store,
                &name,
                member.avatar_url.as_deref(),
                theme::sizes::AVATAR_MEDIUM,
                &member.user_id,
            )),
            Column(Modifier::new().weight(1.0)).child((
                Text(name)
                    .type_style(th.typography.title_medium)
                    .font_weight(FontWeight::BOLD)
                    .max_lines(1)
                    .overflow_ellipsize(),
                details(
                    "pronouns",
                    details_ready && pronouns.is_some(),
                    Text(pronouns.clone().unwrap_or_default())
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ),
                Text(member.user_id.clone())
                    .type_style(th.typography.body_small)
                    .color(th.on_surface_variant)
                    .max_lines(1)
                    .overflow_ellipsize()
                    .modifier(
                        super::core::ripple_clickable(th.on_surface_variant).on_click(move || {
                            let _ = crate::platform::clipboard_write(&copy);
                        }),
                    ),
                details(
                    "status",
                    details_ready && !status_line.is_empty(),
                    Text(status_line.clone())
                        .type_style(th.typography.body_small)
                        .color(th.primary)
                        .max_lines(2)
                        .overflow_ellipsize(),
                ),
                if in_call {
                    Row(Modifier::new().gap(Dp(4.0)).align_items(AlignItems::CENTER)).child((
                        Icon(Symbols::call).size(Sp(14.0)).color(th.primary),
                        Text(l10n::text("in_call_chip"))
                            .type_style(th.typography.label_small)
                            .color(th.primary),
                    ))
                } else {
                    Box(Modifier::new())
                },
                details(
                    "shared",
                    details_ready && shared_count > 0,
                    Text(l10n::text_count("shared_rooms_count", shared_count))
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant),
                ),
            )),
        )),
        details(
            "bio",
            details_ready && bio.is_some(),
            Box(Modifier::new()
                .fill_max_width()
                .margin_horizontal(Dp(16.0))
                .margin_vertical(Dp(8.0))
                .clip_rounded(th.shapes.medium)
                .background(th.surface_variant.with_alpha_f32(0.35))
                .padding(Dp(12.0)))
            .child(
                match bio_html {
                    Some(html) => {
                        AnnotatedText(crate::components::formatted_body::parse_formatted_body(
                            &crate::components::message::body_request(
                                &html,
                                th.surface_variant,
                                th.on_surface,
                            ),
                        ))
                    }
                    None => Text(bio.clone().unwrap_or_default()),
                }
                .color(th.on_surface)
                .type_style(th.typography.body_medium)
                .max_lines(6)
                .overflow_ellipsize(),
            ),
        ),
    ];
    if let Some(banner) = profile_banner(&store, profile.banner_url.as_deref()) {
        if let Some(shown) = &banner_shown {
            shown.set(details_ready);
        }
        rows.insert(0, details("banner", details_ready, banner));
    }
    rows.push(HorizontalDivider(Default::default()));
    let moderation_dialog_view = if let Some(selected) = action.get() {
        let busy = pending_edit.pending();
        let set_reason = reason.clone();
        let cancel_action = action.clone();
        let dialog_state = moderation_dialog.clone();
        let dismiss_action = action.clone();
        let dismiss_dialog = moderation_dialog.clone();
        let submit = {
            let (room, user) = (member.room_id.clone(), member.user_id.clone());
            let reason = reason.clone();
            let error = error.clone();
            let pending_edit = pending_edit.clone();
            let pending_kind = pending_kind.clone();
            let store = store.clone();
            move || {
                if busy {
                    return;
                }
                let (room, user) = (room.clone(), user.clone());
                let text = reason.get();
                let text = (!text.is_empty()).then_some(text);
                error.set(None);
                pending_kind.set(Some(selected));
                pending_edit.start(&store, move |client| async move {
                    match selected {
                        ModerationAction::Kick => client.kick_user(room, user, text).await,
                        ModerationAction::Ban => client.ban_user(room, user, text).await,
                        ModerationAction::Unban => client.unban_user(room, user, text).await,
                        ModerationAction::Ignore => client.ignore_user(user).await,
                    }
                });
            }
        };
        let (title, message) = match selected {
            ModerationAction::Kick => (
                l10n::text_with("remove_user_named", &[&member_name]),
                l10n::text("they_will_be_removed_from_this_room_but_can_rejoin_if_invited"),
            ),
            ModerationAction::Ban => (
                l10n::text_with("ban_user_named", &[&member_name]),
                l10n::text("they_will_be_removed_and_won_t_be_able_to_rejoin_unless_unbanned"),
            ),
            _ => (String::new(), String::new()),
        };
        let confirm_store = store.clone();
        let confirm_action = action.clone();
        let confirm_dialog = moderation_dialog.clone();
        AlertDialog(
            moderation_dialog.clone(),
            Text(title),
            Column(Modifier::new().gap(theme::spacing::MD)).child((
                Text(message),
                OutlinedTextField(
                    Modifier::new().fill_max_width(),
                    reason.get(),
                    move |text| set_reason.set(text),
                    OutlinedTextFieldConfig {
                        label: Some(l10n::text("reason_optional")),
                        single_line: true,
                        ..Default::default()
                    },
                ),
            )),
            Button(
                Modifier::new(),
                move || {
                    submit();
                    confirm_dialog.dismiss();
                    confirm_action.set(None);
                },
                ButtonConfig {
                    enabled: !busy,
                    colors: matches!(selected, ModerationAction::Ban).then_some(ButtonColors {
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
                move || {
                    dismiss_dialog.dismiss();
                    dismiss_action.set(None);
                },
                ButtonConfig::default(),
                || Text(l10n::text("cancel")),
            )),
            AlertDialogConfig {
                properties: DialogProperties {
                    on_dismiss_request: Some(Rc::new(move || {
                        dialog_state.dismiss();
                        cancel_action.set(None);
                    })),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    } else {
        Box(Modifier::new())
    };
    let permissions_result = permissions.value();
    let permissions_loading = permissions.pending();
    let loaded_permissions = permissions_result.as_ref().and_then(|r| r.as_ref().ok());
    let hidden = sages_core::ActionAvailability::hidden();
    let checking_dm = sages_core::ActionAvailability::disabled(l10n::text(
        "checking_whether_you_can_start_a_conversation",
    ));
    let dm_availability = match loaded_permissions {
        Some(state) => &state.direct_message,
        None if permissions_loading => &checking_dm,
        None => &hidden,
    };
    let kick_availability = loaded_permissions
        .map(|state| &state.kick)
        .unwrap_or(&hidden);
    let ban_availability = loaded_permissions
        .map(|state| &state.ban)
        .unwrap_or(&hidden);
    let unban_availability = loaded_permissions
        .map(|state| &state.unban)
        .unwrap_or(&hidden);
    let is_banned = loaded_permissions
        .is_some_and(|state| state.membership.eq_ignore_ascii_case("ban"))
        || member.is_banned();
    let can_moderate = loaded_permissions.is_some()
        && (kick_availability.presentation != ActionPresentation::Hidden
            || ban_availability.presentation != ActionPresentation::Hidden
            || (is_banned && unban_availability.presentation != ActionPresentation::Hidden));
    {
        if dm_availability.presentation != ActionPresentation::Hidden {
            let (room, user) = (member.room_id.clone(), member.user_id.clone());
            let dm_store = store.clone();
            let dm_enabled = dm_availability.presentation == ActionPresentation::Enabled;
            rows.push(action_item(
                Symbols::chat,
                l10n::text("send_direct_message"),
                (!dm_enabled)
                    .then(|| dm_availability.reason.clone())
                    .flatten(),
                th.on_surface,
                dm_enabled,
                Rc::new(move || {
                    if !pending_dm.pending() {
                        let (room, user) = (room.clone(), user.clone());
                        pending_dm.start(&dm_store, move |client| async move {
                            client.ensure_dm_if_allowed(room, user).await
                        });
                    }
                }),
            ));
        }
        {
            let room_profile_value = room_profile
                .value()
                .and_then(Result::ok)
                .and_then(|rc| (*rc).clone());
            let is_dm_partner = room_profile_value.as_ref().is_some_and(|p| p.is_dm)
                && store.active_user_id().as_deref() != Some(member.user_id.as_str());
            let dm_verified = partner_verified
                .value()
                .and_then(Result::ok)
                .map(|rc| *rc)
                .unwrap_or(false);
            if is_dm_partner && dm_verified {
                rows.push(action_item(
                    Symbols::verified_user_filled,
                    l10n::text("verified"),
                    None,
                    repose_core::Color(0x4C, 0xAF, 0x50, 0xFF),
                    false,
                    Rc::new(|| {}),
                ));
            } else if is_dm_partner && room_profile_value.as_ref().is_some_and(|p| p.is_encrypted) {
                let member_user = member.user_id.clone();
                let verify_store = store.clone();
                rows.push(action_item(
                    Symbols::verified_user_filled,
                    l10n::text("verify_user"),
                    Some(l10n::text("start_an_emoji_verification_with_them")),
                    th.on_surface,
                    true,
                    Rc::new(move || {
                        let _ = verify_store.commands.send(Command::Verify {
                            user: member_user.clone(),
                            device: None,
                            incoming: None,
                        });
                    }),
                ));
            }
        }
        {
            let user_id = member.user_id.clone();
            rows.push(action_item(
                Symbols::share,
                l10n::text("share_profile"),
                Some(format!("https://matrix.to/#/{user_id}")),
                th.on_surface,
                true,
                Rc::new(move || {
                    let link = format!("https://matrix.to/#/{user_id}");
                    if crate::platform::clipboard_write(&link).is_ok() {
                        crate::app::show_snackbar(l10n::text("copied_to_clipboard"));
                    }
                }),
            ));
        }
        if store.active_user_id().as_deref() != Some(member.user_id.as_str()) {
            let ignore_store = store.clone();
            let ignore_pending = pending_edit.clone();
            let ignore_kind = pending_kind.clone();
            let ignore_user = member.user_id.clone();
            rows.push(action_item(
                Symbols::block,
                l10n::text("ignore_user"),
                Some(l10n::text("hide_their_messages_everywhere")),
                th.on_surface,
                true,
                Rc::new(move || {
                    if ignore_pending.pending() {
                        return;
                    }
                    let user = ignore_user.clone();
                    ignore_kind.set(Some(ModerationAction::Ignore));
                    ignore_pending.start(&ignore_store, move |client| async move {
                        client.ignore_user(user).await
                    });
                }),
            ));
        }
        let moderation_start = rows.len();
        if can_moderate {
            rows.push(Box(Modifier::new().height(Dp(8.0))));
            rows.push(HorizontalDivider(Default::default()));
            rows.push(Box(Modifier::new().height(Dp(8.0))));
            rows.push(
                Text(l10n::text("moderation"))
                    .type_style(th.typography.label_medium)
                    .color(th.on_surface_variant)
                    .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0)))),
            );
            if is_banned {
                if unban_availability.presentation != ActionPresentation::Hidden {
                    let unban_enabled =
                        unban_availability.presentation == ActionPresentation::Enabled;
                    let unban_store = store.clone();
                    let unban_pending = pending_edit.clone();
                    let unban_kind = pending_kind.clone();
                    let (unban_room, unban_user) = (member.room_id.clone(), member.user_id.clone());
                    rows.push(action_item(
                        Symbols::cancel,
                        l10n::text("unban_user"),
                        Some(
                            unban_availability
                                .reason
                                .clone()
                                .filter(|_| !unban_enabled)
                                .unwrap_or_else(|| l10n::text("allow_them_to_rejoin")),
                        ),
                        th.on_surface,
                        unban_enabled,
                        Rc::new(move || {
                            if unban_pending.pending() {
                                return;
                            }
                            let (room, user) = (unban_room.clone(), unban_user.clone());
                            unban_kind.set(Some(ModerationAction::Unban));
                            unban_pending.start(&unban_store, move |client| async move {
                                client.unban_user(room, user, None).await
                            });
                        }),
                    ));
                }
            } else {
                if kick_availability.presentation != ActionPresentation::Hidden {
                    let kick_enabled =
                        kick_availability.presentation == ActionPresentation::Enabled;
                    let kick_action = action.clone();
                    let kick_reason = reason.clone();
                    let kick_dialog = moderation_dialog.clone();
                    rows.push(action_item(
                        Symbols::exit_to_app,
                        l10n::text("remove_from_room"),
                        Some(
                            kick_availability
                                .reason
                                .clone()
                                .filter(|_| !kick_enabled)
                                .unwrap_or_else(|| l10n::text("kick_user_from_this_room")),
                        ),
                        th.error,
                        kick_enabled,
                        Rc::new(move || {
                            let _ = &kick_reason;
                            kick_action.set(Some(ModerationAction::Kick));
                            kick_dialog.show();
                        }),
                    ));
                }
                if ban_availability.presentation != ActionPresentation::Hidden {
                    let ban_enabled = ban_availability.presentation == ActionPresentation::Enabled;
                    let ban_action = action.clone();
                    let ban_reason = reason.clone();
                    let ban_dialog = moderation_dialog.clone();
                    rows.push(action_item(
                        Symbols::block,
                        l10n::text("ban_from_room"),
                        Some(
                            ban_availability
                                .reason
                                .clone()
                                .filter(|_| !ban_enabled)
                                .unwrap_or_else(|| {
                                    l10n::text("permanently_remove_and_prevent_rejoining")
                                }),
                        ),
                        th.error,
                        ban_enabled,
                        Rc::new(move || {
                            let _ = &ban_reason;
                            ban_action.set(Some(ModerationAction::Ban));
                            ban_dialog.show();
                        }),
                    ));
                }
            }
        }
        // Kept outside the condition so the keyed AnimatedVisibility exists
        // before the action states arrive; otherwise it is created already
        // visible and never animates.
        let moderation_rows: Vec<View> = rows.split_off(moderation_start);
        rows.push(details(
            "moderation",
            details_ready && can_moderate,
            Column(Modifier::new()).with_children(moderation_rows),
        ));
    }

    if let Some(error) = error.get() {
        rows.push(
            Text(error)
                .color(th.error)
                .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0)))),
        );
    }
    rows.push(Box(Modifier::new().height(Dp(8.0))));
    rows.push(HorizontalDivider(Default::default()));
    rows.push(Box(Modifier::new().height(Dp(8.0))));
    let (devices_list, devices_failed) = match devices.value() {
        Some(Ok(list)) => (Some((*list).clone()), false),
        Some(Err(_)) => (None, true),
        None => (None, false),
    };
    let devices_loading = devices.pending();
    {
        let toggle = show_devices.clone();
        let mut toggle_children: Vec<View> = vec![
            Icon(Symbols::devices)
                .size(Sp(24.0))
                .color(th.on_surface_variant),
            Box(Modifier::new().width(theme::spacing::MD)),
            Text(l10n::text("devices"))
                .type_style(th.typography.title_small)
                .font_weight(FontWeight::MEDIUM)
                .modifier(Modifier::new().weight(1.0)),
        ];
        if let Some(list) = &devices_list {
            toggle_children.push(
                Text(list.len().to_string())
                    .type_style(th.typography.body_small)
                    .color(th.on_surface_variant),
            );
            toggle_children.push(Box(Modifier::new().width(theme::spacing::SM)));
        }
        if devices_loading {
            toggle_children.push(CircularProgressIndicator(
                None,
                CircularProgressIndicatorConfig {
                    size: Dp(16.0),
                    stroke_width: Dp(2.0),
                    ..Default::default()
                },
            ));
            toggle_children.push(Box(Modifier::new().width(theme::spacing::SM)));
        }
        toggle_children.push(
            Icon(if show_devices.get() {
                Symbols::expand_less
            } else {
                Symbols::expand_more
            })
            .size(Sp(24.0))
            .color(th.on_surface_variant),
        );
        rows.push(
            Row(super::core::ripple_clickable(th.on_surface_variant)
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(12.0)))
                .align_items(AlignItems::CENTER)
                .on_click(move || toggle.set(!toggle.get())))
            .with_children(toggle_children),
        );
    }
    rows.push(details(
        "devices",
        show_devices.get() && (devices_list.is_some() || devices_failed),
        if devices_failed {
            Text(l10n::text("device_list_failed"))
                .type_style(th.typography.body_small)
                .color(th.error)
                .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0))))
        } else if let Some(list) = &devices_list {
            if list.is_empty() {
                Text(l10n::text("no_devices_found"))
                    .type_style(th.typography.body_small)
                    .color(th.on_surface_variant)
                    .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0))))
            } else {
                let rows = Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                        .gap(theme::spacing::XS),
                )
                .with_children(list.iter().map(member_device_row).collect());
                repose_ui::scroll::ScrollArea(
                    Modifier::new().fill_max_width().max_height(Dp(300.0)),
                    repose_ui::scroll::remember_scroll_state(format!("{key}:devices-scroll")),
                    rows,
                )
            }
        } else {
            Box(Modifier::new())
        },
    ));
    let body = Column(Modifier::new().fill_max_width().padding_values(
        repose_core::PaddingValues {
            left: Dp::ZERO,
            right: Dp::ZERO,
            top: Dp::ZERO,
            bottom: theme::spacing::XXL,
        },
    ))
    .with_children(rows);
    ZStack(Modifier::new().fill_max_width()).child((body, moderation_dialog_view))
}

fn member_device_row(device: &sages_core::DeviceSummary) -> View {
    let th = theme();
    let label = if device.display_name.is_empty() {
        device.device_id.clone()
    } else {
        device.display_name.clone()
    };
    let mut label_children = vec![
        Text(label)
            .type_style(th.typography.title_small)
            .font_weight(FontWeight::MEDIUM)
            .max_lines(1)
            .overflow_ellipsize(),
        Text(device.device_id.clone())
            .type_style(th.typography.body_small)
            .color(th.on_surface_variant)
            .max_lines(1)
            .overflow_ellipsize(),
    ];
    if device.signing_key_changed {
        label_children.push(
            Text(l10n::text("signing_key_changed"))
                .type_style(th.typography.body_small)
                .color(th.error),
        );
    }
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(pad_v(Dp(4.0)))
        .align_items(AlignItems::CENTER))
    .child((
        Icon(if device.verified {
            Symbols::verified_user_filled
        } else {
            Symbols::mobile
        })
        .size(Sp(20.0))
        .color(if device.verified {
            theme::VERIFIED
        } else {
            th.on_surface_variant
        }),
        Box(Modifier::new().width(theme::spacing::MD)),
        Column(Modifier::new().weight(1.0)).with_children(label_children),
        if device.is_own {
            Surface(
                SurfaceConfig {
                    color: th.primary_container,
                    shape_radius: th.shapes.small,
                    ..Default::default()
                },
                || {
                    Text(l10n::text("this_device"))
                        .type_style(th.typography.label_small)
                        .color(th.on_primary_container)
                        .modifier(Modifier::new().padding_values(pad_hv(Dp(6.0), Dp(2.0))))
                },
            )
        } else {
            Box(Modifier::new())
        },
    ))
}

fn plain_action_item(
    icon: repose_material::Symbol,
    label: String,
    color: Color,
    on_click: Rc<dyn Fn()>,
) -> View {
    action_item(icon, label, None, color, true, on_click)
}

fn action_item(
    icon: repose_material::Symbol,
    label: String,
    subtitle: Option<String>,
    color: Color,
    enabled: bool,
    on_click: Rc<dyn Fn()>,
) -> View {
    let resolved = if enabled {
        color
    } else {
        theme().on_surface_variant
    };
    ListItem(
        label,
        subtitle,
        None,
        Some(Icon(icon).size(Sp(24.0)).color(resolved)),
        None,
        enabled.then_some(on_click),
        None,
        ListItemConfig {
            enabled: true,
            colors: ListItemColors {
                headline_color: resolved,
                leading_icon_color: resolved,
                ..Default::default()
            },
            supporting_font_size: Some(theme().typography.body_small.font_size),
            supporting_line_height: Some(theme().typography.body_small.line_height),
            ..Default::default()
        },
    )
    .modifier(Modifier::new().alpha(if enabled { 1.0 } else { 0.6 }))
}

fn message_preview(store: &Store, event: &MessageEvent) -> View {
    let th = theme();
    let time = format::format_time(event.timestamp_ms, store.settings.get().use_24_hour_time);
    Surface(
        SurfaceConfig {
            color: th.surface_variant,
            shape_radius: th.shapes.medium,
            modifier: Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM)),
            ..Default::default()
        },
        {
            let preview = format::display_preview(event);
            move || {
                Column(Modifier::new().padding(theme::spacing::MD)).child((
                    Row(Modifier::new()
                        .align_items(AlignItems::CENTER)
                        .gap(theme::spacing::SM))
                    .child((
                        Text(event.sender.clone())
                            .type_style(th.typography.label_medium)
                            .font_weight(FontWeight::MEDIUM)
                            .color(th.primary)
                            .max_lines(1)
                            .overflow_ellipsize()
                            .modifier(Modifier::new().weight_with_fill(1.0, false)),
                        Text(time)
                            .type_style(th.typography.label_small)
                            .color(th.on_surface_variant),
                    )),
                    Box(Modifier::new().height(theme::spacing::XS)),
                    Text(preview)
                        .type_style(th.typography.body_medium)
                        .max_lines(2)
                        .overflow_ellipsize(),
                ))
            }
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReactionPicker {
    Emoji,
    Pack,
}

fn reaction_icon(store: &Store, key: &str, size: Dp) -> View {
    if key.starts_with("mxc://") {
        let handle = store.image_handle(&Store::file_image_key(key, 64));
        if let Some(image) = handle {
            return Image(Modifier::new().size(size, size), image)
                .image_fit(repose_core::ImageFit::Contain);
        }
        store.request_image_file(key, 64);
        return Box(Modifier::new()
            .size(size, size)
            .clip_rounded(size * 0.2)
            .background(theme().surface_container_highest));
    }
    Center(Modifier::new().size(size, size)).child(Text(key).size(Sp(size.0 * 0.5)).max_lines(1))
}

fn send_sheet_reaction(store: &Store, event: &MessageEvent, key: String) {
    if !event.event_id.is_empty() && !key.trim().is_empty() {
        let _ = store.commands.send(Command::React {
            room_id: event.room_id.clone(),
            event_id: event.event_id.clone(),
            key,
            thread_root_event_id: event.thread_root_event_id.clone(),
        });
        store.message_actions.set(None);
    }
}

fn quick_reactions_row(
    store: Rc<Store>,
    event: &MessageEvent,
    picker: Rc<Signal<Option<ReactionPicker>>>,
) -> View {
    let th = theme();
    let reactions = parse_quick_reactions(&store.settings.get().quick_reactions);
    let mut children = Vec::new();
    let button = || SurfaceConfig {
        modifier: Modifier::new().size(Dp(48.0), Dp(48.0)),
        shape_radius: Dp(24.0),
        color: th.surface_container_low,
        ..Default::default()
    };
    for key in reactions {
        let click_store = store.clone();
        let schedule_store = store.clone();
        let room = event.room_id.clone();
        let id = event.event_id.clone();
        let schedule_key = key.clone();
        let event = event.clone();
        let icon = reaction_icon(&store, &key, Dp(26.0));
        let mut config = button();
        config.modifier = scheduled::send_later_click(
            config.modifier,
            move || send_sheet_reaction(&click_store, &event, key.clone()),
            move || {
                scheduled::schedule_action(
                    &schedule_store,
                    &room,
                    &id,
                    scheduled::MessageAction::Reaction(schedule_key.clone()),
                )
            },
        );
        children.push(Surface(config, || {
            Center(Modifier::new().fill_max_size()).child(icon)
        }));
    }
    for (symbol, mode, label) in [
        (Symbols::add, ReactionPicker::Emoji, "more_emoji"),
        (Symbols::image, ReactionPicker::Pack, "react_with_an_image"),
    ] {
        let picker = picker.clone();
        let mut config = button();
        config.modifier = config.modifier.semantics(
            repose_core::Semantics::new(repose_core::Role::Button).with_label(l10n::text(label)),
        );
        children.push(ClickableSurface(
            move || picker.set(Some(mode)),
            config,
            || Center(Modifier::new().fill_max_size()).child(Icon(symbol).size(Sp(20.0))),
        ));
    }
    HorizontalScrollArea(
        Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(theme::spacing::LG, Dp::ZERO)),
        remember_with_key(
            "quick_reactions_scroll",
            repose_core::scroll::HorizontalScrollState::new,
        ),
        Row(Modifier::new()
            .gap(theme::spacing::SM)
            .align_items(AlignItems::CENTER))
        .with_children(children),
    )
}

fn reaction_picker(
    store: Rc<Store>,
    event: &MessageEvent,
    mode: ReactionPicker,
    picker: Rc<Signal<Option<ReactionPicker>>>,
) -> View {
    let th = theme();
    let mut rows = Vec::new();
    let close = picker.clone();
    rows.push(
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER))
        .child((
            crate::components::core::icon_button(Symbols::arrow_back, move || close.set(None)),
            Text(l10n::text(if mode == ReactionPicker::Emoji {
                "quick_reactions"
            } else {
                "quick_reactions_from_packs"
            }))
            .type_style(th.typography.title_medium),
        )),
    );
    if mode == ReactionPicker::Emoji {
        let event = event.clone();
        let text_event = event.clone();
        let text_store = store.clone();
        let schedule_store = store.clone();
        let room = event.room_id.clone();
        let id = event.event_id.clone();
        rows.push(super::emoji_picker::emoji_browser_with_text_reaction(
            store.clone(),
            "room:reaction-emoji",
            Rc::new(move |key| {
                send_sheet_reaction(&store, &event, key);
            }),
            Some(Rc::new(move |text| {
                send_sheet_reaction(&text_store, &text_event, text);
            })),
            Some(Rc::new(move |key| {
                picker.set(None);
                scheduled::schedule_action(
                    &schedule_store,
                    &room,
                    &id,
                    scheduled::MessageAction::Reaction(key),
                );
            })),
        ));
        return Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(repose_core::PaddingValues {
                    left: Dp(12.0),
                    right: Dp(12.0),
                    top: Dp(12.0),
                    bottom: theme::spacing::XXL,
                })
                .gap(Dp(8.0)),
        )
        .with_children(rows);
    }
    let keys: Vec<String> = {
        let key = format!("message:reaction-packs:{}", event.room_id);
        let request = remember_with_key(
            &key,
            crate::request::Request::<Vec<sages_core::ImagePackSummary>>::new,
        );
        let started = remember_with_key(format!("{key}:started"), || Cell::new(false));
        if !started.replace(true) {
            let room = event.room_id.clone();
            request.start(&store, move |client| async move {
                client.list_image_packs(room).await
            });
        }
        match request.value() {
            Some(Ok(packs)) => packs
                .iter()
                .flat_map(|pack| pack.images.iter())
                .map(|image| image.mxc_url.clone())
                .collect(),
            Some(Err(message)) => {
                rows.push(Text(message).color(th.error));
                return Column(Modifier::new().fill_max_width().padding_values(
                    repose_core::PaddingValues {
                        left: Dp(12.0),
                        right: Dp(12.0),
                        top: Dp(12.0),
                        bottom: theme::spacing::XXL,
                    },
                ))
                .with_children(rows);
            }
            None => {
                rows.push(repose_material::material3::CircularProgressIndicator(
                    None,
                    Default::default(),
                ));
                return Column(Modifier::new().fill_max_width().padding_values(
                    repose_core::PaddingValues {
                        left: Dp(12.0),
                        right: Dp(12.0),
                        top: Dp(12.0),
                        bottom: theme::spacing::XXL,
                    },
                ))
                .with_children(rows);
            }
        }
    };
    if keys.is_empty() {
        rows.push(Text(l10n::text("no_quick_reactions")).color(th.on_surface_variant));
    } else {
        rows.push(
            FlowRow(
                Modifier::new().fill_max_width().gap(Dp(4.0)),
                Default::default(),
            )
            .with_children(
                keys.into_iter()
                    .map(|key| {
                        let store = store.clone();
                        let event = event.clone();
                        let icon = reaction_icon(&store, &key, Dp(24.0));
                        Box(Modifier::new()
                            .size(Dp(48.0), Dp(48.0))
                            .align_items(AlignItems::CENTER)
                            .justify_content(JustifyContent::CENTER)
                            .on_click(move || send_sheet_reaction(&store, &event, key.clone())))
                        .child(icon)
                    })
                    .collect(),
            ),
        );
    }
    Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(repose_core::PaddingValues {
                left: Dp(12.0),
                right: Dp(12.0),
                top: Dp(12.0),
                bottom: theme::spacing::XXL,
            })
            .gap(Dp(8.0)),
    )
    .with_children(rows)
}

pub fn message_action_sheet(store: Rc<Store>, state: Rc<SheetState>) -> View {
    let th = theme();
    let snapshot = store.message_actions.get();
    let mut children: Vec<View> = Vec::new();
    let picker = remember_with_key("message:reaction-picker", || signal(None::<ReactionPicker>));
    if snapshot.is_none() {
        picker.set(None);
    }

    if let Some(event) = snapshot {
        if let Some(mode) = picker.get() {
            let content = reaction_picker(store, &event, mode, picker);
            let content = scroll_sheet_content(&state, content);
            return ModalBottomSheet(state, Modifier::new(), content, Default::default());
        }
        let is_mine = store.active_user_id().as_deref() == Some(event.sender.as_str());
        let in_thread = store.thread_root_id.get().is_some();
        let room_id = event.room_id.clone();
        let event_id = event.event_id.clone();
        let is_redacted = event.is_redacted;
        let is_pinned = store.pinned_ids.get().iter().any(|id| id == &event_id);
        let permissions = store.chat_permissions.get();
        let pin_enabled = !event_id.is_empty()
            && (!is_redacted || is_pinned)
            && permissions.as_ref().is_some_and(|permissions| {
                permissions.pin.presentation == sages_core::ActionPresentation::Enabled
            });
        let can_react = permissions.as_ref().is_none_or(|permissions| {
            permissions.send_reaction.presentation == sages_core::ActionPresentation::Enabled
        });
        let cancel_store = store.clone();
        let reply_store = store.clone();
        let edit_store = store.clone();
        let select_store = store.clone();
        let share_store = store.clone();
        let forward_store = store.clone();
        let pin_store = store.clone();
        let bookmark_store = store.clone();
        let bookmarked_store = store.clone();
        let mark_read_store = store.clone();
        let retry_store = store.clone();
        let delete_store = store.clone();
        let report_store = store.clone();

        let dismiss: Rc<dyn Fn()> = Rc::new({
            let s = store.clone();
            let picker = picker.clone();
            move || {
                picker.set(None);
                s.message_actions.set(None);
            }
        });

        children.push(message_preview(&store, &event));

        if can_react && !is_redacted && !event_id.is_empty() {
            children.push(Box(Modifier::new().height(theme::spacing::SM)));
            children.push(
                Text(l10n::text("quick_reactions"))
                    .type_style(th.typography.label_large)
                    .font_weight(FontWeight::MEDIUM)
                    .modifier(Modifier::new().padding_values(pad_hv(theme::spacing::LG, Dp::ZERO))),
            );
            children.push(Box(Modifier::new().height(theme::spacing::SM)));
            children.push(quick_reactions_row(store.clone(), &event, picker));
            children.push(Box(Modifier::new().height(theme::spacing::SM)));
        }
        children.push(HorizontalDivider(
            repose_material::material3::DividerConfig {
                color: th.outline_variant,
                thickness: Dp(1.0),
                modifier: Modifier::new().padding_values(pad_hv(theme::spacing::LG, Dp::ZERO)),
            },
        ));
        children.push(Box(Modifier::new().height(theme::spacing::XS)));

        let mut actions: Vec<View> = Vec::new();
        let mut add_action =
            |icon: repose_material::Symbol, label: String, color: Color, act: Rc<dyn Fn()>| {
                let dismiss = dismiss.clone();
                let wrapped: Rc<dyn Fn()> = Rc::new(move || {
                    dismiss();
                    act();
                });
                actions.push(plain_action_item(icon, label, color, wrapped));
            };

        if is_mine && event.send_state == Some(SendState::Failed) {
            if let Some(txn_id) = event.txn_id.clone().filter(|t| !t.is_empty()) {
                let rid = room_id.clone();
                let r_store = retry_store.clone();
                add_action(
                    Symbols::refresh,
                    l10n::text("retry"),
                    th.on_surface,
                    Rc::new(move || {
                        let _ = r_store.commands.send(Command::RetrySend {
                            room_id: rid.clone(),
                            txn_id: txn_id.clone(),
                        });
                    }),
                );
            }
        }
        if is_mine && format::can_cancel_send(&event) {
            if let Some(txn_id) = event.txn_id.clone().filter(|t| !t.is_empty()) {
                let rid = room_id.clone();
                let c_store = cancel_store.clone();
                let label = if event.send_state == Some(SendState::Failed) {
                    l10n::text("remove_message")
                } else {
                    l10n::text("cancel_sending")
                };
                add_action(
                    Symbols::close,
                    label,
                    th.on_surface,
                    Rc::new(move || {
                        let _ = c_store.commands.send(Command::CancelSend {
                            room_id: rid.clone(),
                            txn_id: txn_id.clone(),
                        });
                    }),
                );
            }
        }

        let menu_order = parse_message_menu_order(&store.settings.get().message_menu_order);
        for action in menu_order {
            match action {
                "Reply" => {
                    if !is_redacted && !event_id.is_empty() {
                        let ev = event.clone();
                        let r_store = reply_store.clone();
                        add_action(
                            Symbols::reply,
                            l10n::text("reply_action"),
                            th.on_surface,
                            Rc::new(move || {
                                r_store.cancel_message_edit();
                                r_store.reply_to.set(Some(ev.clone()));
                            }),
                        );
                    }
                }
                "ReplyInThread" if !in_thread => {
                    if !is_redacted && !event_id.is_empty() {
                        let rid = room_id.clone();
                        let thread_root = event
                            .thread_root_event_id
                            .clone()
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(|| event_id.clone());
                        let room_name = store.active_room_name.get();
                        let r_store = reply_store.clone();
                        add_action(
                            Symbols::gesture,
                            l10n::text("reply_in_thread"),
                            th.on_surface,
                            Rc::new(move || {
                                r_store.open_thread(
                                    rid.clone(),
                                    thread_root.clone(),
                                    room_name.clone(),
                                    None,
                                );
                            }),
                        );
                    }
                }
                "Edit" => {
                    if is_mine
                        && !is_redacted
                        && event.send_state != Some(SendState::Failed)
                        && !event_id.trim().is_empty()
                        && (!in_thread || (event.attachment.is_none() && event.poll_data.is_none()))
                    {
                        if event.poll_data.as_ref().is_some_and(|poll| !poll.is_ended) {
                            let event = event.clone();
                            let store = store.clone();
                            add_action(
                                Symbols::bar_chart,
                                l10n::text("edit_poll"),
                                th.on_surface,
                                Rc::new(move || {
                                    store
                                        .poll_editor
                                        .set(Some(super::poll::PollEditor::Edit(event.clone())));
                                }),
                            );
                        } else if event.poll_data.is_none()
                            && (event.attachment.is_some()
                                || (event.sticker.is_none()
                                    && !matches!(
                                        event.event_type,
                                        sages_core::EventType::Location
                                            | sages_core::EventType::LiveLocation
                                    )))
                        {
                            let ev = event.clone();
                            let e_store = edit_store.clone();
                            add_action(
                                Symbols::edit,
                                l10n::text(if ev.attachment.is_some() {
                                    if format::is_media_caption(&ev) {
                                        "edit_caption"
                                    } else {
                                        "add_caption"
                                    }
                                } else {
                                    "edit"
                                }),
                                th.on_surface,
                                Rc::new(move || e_store.begin_message_edit(ev.clone())),
                            );
                            if format::is_media_caption(&event) {
                                let rm_store = edit_store.clone();
                                let rm_ev = event.clone();
                                let rm_room = event.room_id.clone();
                                add_action(
                                    Symbols::close,
                                    l10n::text("remove_caption"),
                                    th.error,
                                    Rc::new(move || {
                                        rm_store.stash_composer_backup();
                                        rm_store.reply_to.set(None);
                                        rm_store.message_text.set(String::new());
                                        rm_store.editing.set(Some(rm_ev.clone()));
                                        rm_store.send_composer(&rm_room);
                                    }),
                                );
                            }
                        }
                    }
                }
                "Copy" => {
                    let body = event.body.clone();
                    add_action(
                        Symbols::content_copy,
                        l10n::text("copy"),
                        th.on_surface,
                        Rc::new(move || {
                            let _ = crate::platform::clipboard_write(&body);
                        }),
                    );
                }
                "Forward" => {
                    if format::is_forwardable(&event) && !event_id.is_empty() {
                        let rid = room_id.clone();
                        let eid = event_id.clone();
                        let f_store = forward_store.clone();
                        add_action(
                            Symbols::forward,
                            l10n::text("forward"),
                            th.on_surface,
                            Rc::new(move || {
                                f_store.push_route(Route::ForwardPicker {
                                    room_id: rid.clone(),
                                    event_ids: vec![eid.clone()],
                                });
                            }),
                        );
                    }
                }
                "Share" if !in_thread => {
                    let body = format::display_preview(&event);
                    let sticker =
                        event
                            .sticker
                            .as_ref()
                            .map(|sticker| sages_core::AttachmentInfo {
                                kind: sages_core::AttachmentKind::Image,
                                mxc_uri: sticker.mxc_uri.clone(),
                                file_name: None,
                                mime: sticker.mime.clone(),
                                size_bytes: sticker.size_bytes,
                                width: sticker.width,
                                height: sticker.height,
                                duration_ms: None,
                                thumbnail_mxc_uri: sticker.thumbnail_mxc_uri.clone(),
                                encrypted: sticker.encrypted.clone(),
                                thumbnail_encrypted: sticker.thumbnail_encrypted.clone(),
                                waveform: None,
                                is_voice: None,
                                blurhash: sticker.blurhash.clone(),
                            });
                    let attachment = event.attachment.clone().or(sticker);
                    let share = store.clone();
                    add_action(
                        Symbols::share,
                        l10n::text(if cfg!(target_family = "wasm") {
                            "download"
                        } else {
                            "share"
                        }),
                        th.on_surface,
                        Rc::new(move || {
                            if let Some(attachment) = &attachment {
                                let _ = share.commands.send(Command::DownloadAttachment {
                                    key: attachment.mxc_uri.clone(),
                                    attachment: attachment.clone(),
                                    destination: crate::store::AttachmentDownload::reveal(
                                        attachment,
                                    ),
                                });
                            } else if crate::platform::clipboard_write(&body).is_ok() {
                                crate::app::show_snackbar(l10n::text("copied_to_clipboard"));
                            }
                        }),
                    );
                }
                "Pin" if !in_thread => {
                    if pin_enabled {
                        let rid = room_id.clone();
                        let eid = event_id.clone();
                        let p_store = pin_store.clone();
                        if is_pinned {
                            add_action(
                                Symbols::push_pin_filled,
                                l10n::text("unpin"),
                                th.on_surface,
                                Rc::new(move || {
                                    let _ = p_store.commands.send(Command::PinEvent {
                                        room_id: rid.clone(),
                                        event_id: eid.clone(),
                                        pin: false,
                                    });
                                }),
                            );
                        } else {
                            add_action(
                                Symbols::push_pin,
                                l10n::text("pin"),
                                th.on_surface,
                                Rc::new(move || {
                                    let _ = p_store.commands.send(Command::PinEvent {
                                        room_id: rid.clone(),
                                        event_id: eid.clone(),
                                        pin: true,
                                    });
                                }),
                            );
                        }
                    }
                }
                "Bookmark" if !in_thread => {
                    if !is_redacted && !event_id.is_empty() {
                        let already = bookmarked_store.is_bookmarked(&room_id, &event_id);
                        let label = if already {
                            l10n::text("remove_bookmark")
                        } else {
                            l10n::text("bookmark")
                        };
                        let brid = room_id.clone();
                        let beid = event_id.clone();
                        let brname = store.active_room_name.get();
                        let bsender = Some(event.sender.clone());
                        let bpreview = format::display_preview_compact(&event);
                        let bts = event.timestamp_ms;
                        let b_store = bookmark_store.clone();
                        add_action(
                            if already {
                                Symbols::bookmark_filled
                            } else {
                                Symbols::bookmark
                            },
                            label,
                            th.on_surface,
                            Rc::new(move || {
                                let _ = b_store.commands.send(Command::ToggleBookmark {
                                    room_id: brid.clone(),
                                    room_name: brname.clone(),
                                    event_id: beid.clone(),
                                    sender: bsender.clone(),
                                    preview: bpreview.clone(),
                                    timestamp_ms: bts,
                                });
                            }),
                        );
                    }
                }
                "MarkRead" if !event_id.is_empty() => {
                    let rid = room_id.clone();
                    let m_store = mark_read_store.clone();
                    let send_public = store.send_receipt_setting(&room_id);
                    let eid = event_id.clone();
                    add_action(
                        Symbols::done,
                        l10n::text("mark_as_read_here"),
                        th.on_surface,
                        Rc::new(move || {
                            m_store
                                .unread_retention_epoch
                                .set(m_store.unread_retention_epoch.get() + 1);
                            let _ = m_store.commands.send(Command::MarkReadAt {
                                room_id: rid.clone(),
                                event_id: eid.clone(),
                                send_public_receipt: send_public,
                            });
                        }),
                    );
                }
                "Select" if !event_id.is_empty() => {
                    let eid = event_id.clone();
                    let s_store = select_store.clone();
                    add_action(
                        Symbols::deselect,
                        l10n::text("select"),
                        th.on_surface,
                        Rc::new(move || {
                            s_store.enter_message_selection(&eid);
                        }),
                    );
                }
                "Info" if !in_thread => {
                    let store = store.clone();
                    let event = event.clone();
                    add_action(
                        Symbols::info,
                        l10n::text("message_info"),
                        th.on_surface,
                        Rc::new(move || {
                            store.message_info.set(Some(event.clone()));
                        }),
                    );
                }
                _ => {}
            }
        }

        let can_delete_others = permissions.as_ref().is_some_and(|permissions| {
            permissions.redact_others.presentation == sages_core::ActionPresentation::Enabled
        });
        let can_delete = !event_id.is_empty() && (is_mine || (!in_thread && can_delete_others));
        let can_report = !in_thread && !event_id.is_empty();
        if can_delete {
            let rid = room_id.clone();
            let eid = event_id.clone();
            let d_store = delete_store.clone();
            add_action(
                Symbols::delete,
                l10n::text("delete"),
                th.error,
                Rc::new(move || {
                    let _ = d_store.commands.send(Command::RedactEvent {
                        room_id: rid.clone(),
                        event_id: eid.clone(),
                    });
                }),
            );
        }
        if can_report {
            let ev = event.clone();
            let r_store = report_store.clone();
            add_action(
                Symbols::flag,
                l10n::text("report"),
                th.error,
                Rc::new(move || {
                    r_store.report_target.set(Some(ev.clone()));
                }),
            );
        }
        let destructive = usize::from(can_delete) + usize::from(can_report);
        if destructive > 0 {
            actions.insert(
                actions.len() - destructive,
                HorizontalDivider(repose_material::material3::DividerConfig {
                    color: th.outline_variant,
                    thickness: Dp(1.0),
                    modifier: Modifier::new()
                        .padding_values(pad_hv(theme::spacing::LG, theme::spacing::XS)),
                }),
            );
        }
        children.extend(actions);
    }

    let sheet_content = Column(Modifier::new().fill_max_width().padding_values(
        repose_core::PaddingValues {
            left: Dp::ZERO,
            right: Dp::ZERO,
            top: Dp::ZERO,
            bottom: theme::spacing::XXL,
        },
    ))
    .with_children(children);

    ModalBottomSheet(
        state.clone(),
        Modifier::new(),
        scroll_sheet_content(&state, sheet_content),
        repose_material::material3::BottomSheetConfig::default(),
    )
}

fn readable_enum_name(raw: &str) -> String {
    if raw.trim().is_empty() {
        return raw.to_string();
    }
    let mut spaced = String::with_capacity(raw.len() + 4);
    let mut prev: Option<char> = None;
    for ch in raw.chars() {
        let c = if ch == '_' { ' ' } else { ch };
        if c.is_uppercase() && prev.is_some_and(|p| p.is_lowercase()) {
            spaced.push(' ');
        }
        spaced.push(c);
        prev = Some(c);
    }
    let lowered = spaced.to_lowercase();
    let mut chars = lowered.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => lowered,
    }
}

const MESSAGE_INFO_READERS_LIMIT: u32 = 100;
const MAX_REACTORS_SHOWN: usize = 100;
type ReactionProfiles = std::collections::HashMap<String, sages_core::DirectoryUser>;

#[derive(Default)]
struct MessageInfoRequests {
    event: RefCell<Option<(String, String)>>,
    readers: crate::request::Request<Vec<sages_core::SeenByEntry>>,
    reactions: crate::request::Request<Vec<sages_core::ReactionSummary>>,
    profiles: crate::request::Request<ReactionProfiles>,
}

impl MessageInfoRequests {
    fn load(&self, store: &Store, event: Option<(String, String)>) {
        if self.event.borrow().as_ref() == event.as_ref() {
            return;
        }
        *self.event.borrow_mut() = event.clone();
        self.profiles.clear();
        let Some((room, id)) = event else {
            self.readers.clear();
            self.reactions.clear();
            return;
        };
        let (reader_room, reader_id) = (room.clone(), id.clone());
        self.readers.start(store, move |client| async move {
            let mut entries = client
                .seen_by_for_event(reader_room, reader_id, MESSAGE_INFO_READERS_LIMIT)
                .await?;
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.ts_ms.unwrap_or(0)));
            Ok(entries)
        });
        self.reactions.start(store, move |client| async move {
            client.reactions_for_event_result(room, id).await
        });
    }

    fn retry(&self, store: &Store) {
        let current = self.event.borrow_mut().take();
        self.load(store, current);
    }

    fn profiles(
        &self,
        store: &Store,
        reactions: &[sages_core::ReactionSummary],
    ) -> Option<Rc<ReactionProfiles>> {
        if let Some(result) = self.profiles.value() {
            return result.ok();
        }
        if !self.profiles.pending()
            && let Some((room, _)) = self.event.borrow().clone()
        {
            let mut seen = std::collections::HashSet::new();
            let users: Vec<_> = reactions
                .iter()
                .flat_map(|group| group.user_ids.iter().take(MAX_REACTORS_SHOWN))
                .filter(|user| seen.insert(user.as_str()))
                .cloned()
                .collect();
            if !users.is_empty() {
                self.profiles.start(store, move |client| async move {
                    client.reaction_profiles(room, users).await
                });
            }
        }
        None
    }
}

fn message_info_user(
    store: &Store,
    id: &str,
    name: &str,
    avatar: Option<&str>,
    size: Dp,
    secondary: Option<String>,
) -> View {
    let th = theme();
    let mut labels = vec![
        Text(name)
            .type_style(th.typography.body_medium)
            .max_lines(1)
            .overflow_ellipsize(),
    ];
    if let Some(secondary) = secondary {
        labels.push(
            Text(secondary)
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant)
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    Row(Modifier::new()
        .fill_max_width()
        .gap(theme::spacing::MD)
        .align_items(AlignItems::CENTER))
    .child((
        super::avatar::palette_avatar(store, name, avatar, size, id),
        Column(Modifier::new().weight(1.0)).with_children(labels),
    ))
}

fn reaction_group(
    store: &Rc<Store>,
    reaction: &sages_core::ReactionSummary,
    profiles: Option<&ReactionProfiles>,
) -> View {
    let th = theme();
    let label = Surface(
        SurfaceConfig {
            shape_radius: Dp(50.0),
            color: th.surface_container,
            border: Some((Dp(1.0), th.surface_container_lowest)),
            ..Default::default()
        },
        || {
            Row(Modifier::new()
                .padding_values(pad_hv(Dp(10.0), Dp(4.0)))
                .align_items(AlignItems::CENTER)
                .gap(Dp(6.0)))
            .child((
                super::reactions::reaction_key_view(store.clone(), &reaction.key),
                Text(reaction.count.to_string())
                    .type_style(th.typography.label_large)
                    .color(th.on_surface_variant),
            ))
        },
    );
    let mut rows = vec![
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(theme::spacing::SM))
        .child((
            label,
            HorizontalDivider(repose_material::material3::DividerConfig {
                modifier: Modifier::new().weight(1.0),
                ..Default::default()
            }),
        )),
    ];
    let shown = reaction.user_ids.len().min(MAX_REACTORS_SHOWN);
    for user_id in reaction.user_ids.iter().take(shown) {
        let profile = profiles.and_then(|profiles| profiles.get(user_id));
        let name = profile
            .and_then(|p| p.display_name.as_deref())
            .unwrap_or(user_id);
        rows.push(message_info_user(
            store,
            user_id,
            name,
            profile.and_then(|p| p.avatar_url.as_deref()),
            Dp(32.0),
            (name != user_id && !user_id.trim().is_empty()).then(|| user_id.clone()),
        ));
    }
    let hidden = reaction.count.saturating_sub(shown as u32);
    if hidden > 0 && shown > 0 {
        rows.push(
            Text(l10n::text_with("more_reactions", &[&hidden.to_string()]))
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant),
        );
    }
    Column(Modifier::new().fill_max_width().gap(theme::spacing::SM)).with_children(rows)
}

pub fn message_info_sheet(store: Rc<Store>) -> View {
    let state = remember_with_key("room:message_info", SheetState::modal);
    let snapshot = store.message_info.get();
    sync_sheet_request(&state, snapshot.is_some(), || store.message_info.set(None));
    let requests = remember_with_key(state.key("requests"), MessageInfoRequests::default);
    requests.load(
        &store,
        snapshot
            .as_ref()
            .filter(|event| !event.event_id.trim().is_empty())
            .map(|event| (event.room_id.clone(), event.event_id.clone())),
    );
    let readers_state = requests.readers.value();
    let reactions_state = requests.reactions.value();
    let th = theme();
    let section = |title, children| {
        Column(
            Modifier::new()
                .fill_max_width()
                .clip_rounded(Dp(16.0))
                .background(th.surface_container_low),
        )
        .child((
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(repose_core::PaddingValues {
                    left: theme::spacing::MD,
                    right: theme::spacing::MD,
                    top: theme::spacing::MD,
                    bottom: theme::spacing::MD,
                }))
            .child(Text(l10n::text(title)).type_style(th.typography.title_small)),
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(1.0))
                .background(th.outline_variant)),
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(theme::spacing::MD)
                    .gap(theme::spacing::SM),
            )
            .with_children(children),
        ))
    };
    let row = |label, value: String| {
        Column(Modifier::new().fill_max_width().gap(theme::spacing::XS)).child((
            Text(l10n::text(label))
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant),
            Text(value).type_style(th.typography.body_medium),
        ))
    };
    let copy_row = |label, value: String| {
        let copied = value.clone();
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER))
        .child((
            Column(Modifier::new().weight(1.0).gap(theme::spacing::XS)).child((
                Text(l10n::text(label))
                    .type_style(th.typography.label_small)
                    .color(th.on_surface_variant),
                Text(value).type_style(th.typography.body_medium),
            )),
            crate::components::core::icon_button(Symbols::content_copy, move || {
                let _ = crate::platform::clipboard_write(&copied);
            }),
        ))
    };
    let mut children = Vec::new();
    if let Some(event) = snapshot {
        let caption = format::media_caption(&event);
        children.push(
            Row(Modifier::new()
                .align_items(AlignItems::CENTER)
                .gap(theme::spacing::SM))
            .child((
                Icon(Symbols::info),
                Text(l10n::text("message_info")).type_style(th.typography.title_medium),
            )),
        );
        children.push(message_preview(&store, &event));
        let mut details = vec![
            row(
                "sender_name",
                event
                    .sender_display_name
                    .clone()
                    .unwrap_or_else(|| event.sender.clone()),
            ),
            copy_row("sender_id", event.sender.clone()),
            row(
                "sent_at",
                format::format_absolute_datetime(event.timestamp_ms),
            ),
            row(
                "message_type",
                readable_enum_name(&format!("{:?}", event.event_type)),
            ),
            row(
                "send_status",
                event.send_state.map_or_else(
                    || l10n::text("sent"),
                    |state| readable_enum_name(&format!("{state:?}")),
                ),
            ),
            row(
                "edited",
                l10n::text(if event.is_edited { "yes" } else { "no" }),
            ),
        ];
        if let Some(reply) = event.reply_to_event_id {
            details.push(copy_row("reply_to_event", reply));
        }
        if let Some(thread) = event.thread_root_event_id {
            details.push(copy_row("thread_root_event", thread));
        }
        if let Some(caption) = caption {
            details.push(copy_row("caption", caption));
        }
        children.push(section("message_details", details));
        if let Some(media) = event.attachment.clone() {
            let type_key = match media.kind {
                sages_core::AttachmentKind::Image => "image",
                sages_core::AttachmentKind::Video => "video",
                sages_core::AttachmentKind::Audio => "audio",
                sages_core::AttachmentKind::File => "file",
            };
            let mut attachment = vec![row("attachment_type", l10n::text(type_key))];
            if let Some(name) = media.file_name.filter(|name| !name.is_empty()) {
                attachment.push(copy_row("attachment_name", name));
            }
            if let Some(mime) = media.mime.filter(|mime| !mime.is_empty()) {
                attachment.push(copy_row("mime_type", mime));
            }
            if let Some(size) = media.size_bytes {
                attachment.push(row("file_size", format::format_bytes(size)));
            }
            if let Some(dimensions) = format::format_dimensions(media.width, media.height) {
                attachment.push(row("dimensions", dimensions));
            }
            if let Some(duration) = format::format_duration_ms(media.duration_ms) {
                attachment.push(row("duration", duration));
            }
            attachment.push(row(
                "encrypted",
                l10n::text(if media.encrypted.is_some() {
                    "yes"
                } else {
                    "no"
                }),
            ));
            children.push(section("attachment_details", attachment));
        }
        let reactions_list = reactions_state
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .filter(|list| !list.is_empty())
            .map_or(event.reactions.as_slice(), |list| list.as_slice());
        let reactions = if requests.reactions.pending() {
            vec![
                Row(Modifier::new()
                    .align_items(AlignItems::CENTER)
                    .gap(theme::spacing::MD))
                .child((
                    CircularWavyProgressIndicator(
                        None,
                        CircularWavyProgressIndicatorConfig {
                            modifier: Modifier::new().size(Dp(18.0), Dp(18.0)),
                            ..Default::default()
                        },
                    ),
                    Text(l10n::text("loading_reactions"))
                        .type_style(th.typography.body_medium)
                        .color(th.on_surface_variant),
                )),
            ]
        } else if matches!(reactions_state, Some(Err(_))) {
            let retry = requests.clone();
            let retry_store = store.clone();
            vec![
                Text(l10n::text("failed_to_load_reactions"))
                    .type_style(th.typography.body_medium)
                    .color(th.error),
                TextButton(
                    Modifier::new(),
                    move || retry.retry(&retry_store),
                    ButtonConfig::default(),
                    || Text(l10n::text("retry")),
                ),
            ]
        } else if reactions_list.is_empty() {
            vec![Text(l10n::text("no_reactions_yet")).type_style(th.typography.body_medium)]
        } else {
            let profiles = requests.profiles(&store, reactions_list);
            reactions_list
                .iter()
                .map(|reaction| reaction_group(&store, reaction, profiles.as_deref()))
                .collect()
        };
        children.push(section("reactions", reactions));

        let reader_rows: Vec<View> = if requests.readers.pending() {
            vec![
                Row(Modifier::new()
                    .align_items(AlignItems::CENTER)
                    .gap(theme::spacing::MD))
                .child((
                    CircularWavyProgressIndicator(
                        None,
                        CircularWavyProgressIndicatorConfig {
                            size: Dp(18.0),
                            ..Default::default()
                        },
                    ),
                    Text(l10n::text("loading_read_receipts"))
                        .type_style(th.typography.body_medium)
                        .color(th.on_surface_variant),
                )),
            ]
        } else {
            match readers_state.as_ref() {
                Some(Err(error)) => {
                    let retry = requests.clone();
                    let retry_store = store.clone();
                    vec![
                        Text(if error.is_empty() {
                            l10n::text("failed_to_load_read_receipts")
                        } else {
                            error.clone()
                        })
                        .type_style(th.typography.body_medium)
                        .color(th.error),
                        TextButton(
                            Modifier::new(),
                            move || retry.retry(&retry_store),
                            Default::default(),
                            || Text(l10n::text("retry")),
                        ),
                    ]
                }
                Some(Ok(entries)) if entries.is_empty() => {
                    vec![
                        Text(l10n::text("no_read_receipts_yet"))
                            .type_style(th.typography.body_medium)
                            .color(th.on_surface_variant),
                    ]
                }
                Some(Ok(entries)) => {
                    let mut rows = vec![
                        Text(l10n::text("read_by"))
                            .type_style(th.typography.label_large)
                            .font_weight(FontWeight::MEDIUM),
                        Box(Modifier::new().height(theme::spacing::XS)),
                    ];
                    for entry in entries.iter() {
                        rows.push(message_info_user(
                            &store,
                            &entry.user_id,
                            entry.display_name.as_deref().unwrap_or(&entry.user_id),
                            entry.avatar_url.as_deref(),
                            Dp(28.0),
                            entry.ts_ms.map(format::format_absolute_datetime),
                        ));
                    }
                    if entries.len() >= MESSAGE_INFO_READERS_LIMIT as usize {
                        rows.push(
                            Text(l10n::text_with(
                                "showing_first_read_receipts",
                                &[&entries.len().to_string()],
                            ))
                            .type_style(th.typography.label_small)
                            .color(th.on_surface_variant),
                        );
                    }
                    rows
                }
                None => vec![
                    Text(l10n::text("no_read_receipts_yet"))
                        .type_style(th.typography.body_medium)
                        .color(th.on_surface_variant),
                ],
            }
        };
        if let Some(json) = event.raw_json.filter(|json| !json.trim().is_empty()) {
            children.push(section(
                "raw_json",
                vec![
                    Text(json.clone())
                        .type_style(th.typography.body_small)
                        .font_family("monospace")
                        .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                            top: theme::spacing::SM,
                            bottom: theme::spacing::SM,
                            ..Default::default()
                        })),
                    crate::components::core::icon_button(Symbols::content_copy, move || {
                        let _ = crate::platform::clipboard_write(&json);
                    }),
                ],
            ));
        }
        children.push(section("read_receipts", reader_rows));
        let mut advanced = Vec::new();
        if !event.event_id.is_empty() {
            advanced.push(copy_row("event_id", event.event_id.clone()));
        }
        if let Some(txn) = event.txn_id.clone().filter(|id| !id.is_empty()) {
            advanced.push(copy_row("transaction_id", txn));
        }
        if let Some(media) = event.attachment.as_ref() {
            advanced.push(copy_row("mxc_uri", media.mxc_uri.clone()));
        }
        if !advanced.is_empty() {
            children.push(section("advanced", advanced));
        }
    }
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding(theme::spacing::LG)
            .gap(theme::spacing::MD),
    )
    .with_children(children);
    let content = scroll_sheet_content(&state, content);
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

pub fn read_receipts_sheet(store: Rc<Store>, state: Rc<SheetState>) -> View {
    let th = theme();
    let snapshot = store.read_receipts.get();
    let mut children: Vec<View> = Vec::new();

    if let Some(ui) = snapshot {
        children.push(Text(l10n::text("read_by")).type_style(th.typography.title_large));

        if ui.entries.is_empty() {
            children.push(
                Text(l10n::text("no_read_receipts_yet"))
                    .type_style(th.typography.body_medium)
                    .color(th.on_surface_variant),
            );
        } else {
            let mut entries = ui.entries.clone();
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.ts_ms.unwrap_or(0)));
            for entry in entries {
                let name = entry
                    .display_name
                    .clone()
                    .unwrap_or_else(|| entry.user_id.clone());
                let member_store = store.clone();
                let target = RoomMemberTarget::new(
                    store.active_room.get().unwrap_or_default(),
                    entry.user_id.clone(),
                    entry.display_name.clone(),
                    entry.avatar_url.clone(),
                    "",
                );
                let mut text_children: Vec<View> = vec![
                    Text(name.clone())
                        .type_style(th.typography.body_large)
                        .font_weight(FontWeight::MEDIUM)
                        .color(th.on_surface)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ];
                if let Some(ts) = entry.ts_ms {
                    text_children.push(
                        Text(format::format_absolute_datetime(ts))
                            .type_style(th.typography.body_medium)
                            .color(th.on_surface_variant),
                    );
                }
                children.push(
                    Row(Modifier::new()
                        .fill_max_width()
                        .align_items(AlignItems::CENTER)
                        .gap(Dp(16.0))
                        .on_click(move || {
                            member_store.read_receipts.set(None);
                            member_store.select_room_member(target.clone());
                        }))
                    .child((
                        crate::components::avatar::palette_avatar(
                            &store,
                            &name,
                            entry.avatar_url.as_deref(),
                            Dp(44.0),
                            &entry.user_id,
                        ),
                        Column(Modifier::new().weight(1.0)).with_children(text_children),
                    )),
                );
            }
        }
    }

    let sheet_content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(repose_core::PaddingValues {
                left: Dp(24.0),
                right: Dp(24.0),
                top: Dp(24.0),
                bottom: theme::spacing::XXL,
            })
            .gap(Dp(12.0)),
    )
    .with_children(children);

    ModalBottomSheet(
        state.clone(),
        Modifier::new(),
        scroll_sheet_content(&state, sheet_content),
        repose_material::material3::BottomSheetConfig::default(),
    )
}

pub fn seen_by_chip(
    store: Rc<Store>,
    entries: Vec<sages_core::SeenByEntry>,
    on_click: Rc<dyn Fn()>,
) -> View {
    let th = theme();
    if !store.settings.get().show_read_receipt_avatars {
        return Box(Modifier::new());
    }
    let shown: Vec<_> = entries.iter().take(3).cloned().collect();
    let overflow = entries.len().saturating_sub(shown.len());
    let mut avatars: Vec<View> = Vec::new();
    for (index, entry) in shown.iter().enumerate() {
        let offset = 12.0 * index as f32;
        let name = entry
            .display_name
            .clone()
            .unwrap_or_else(|| entry.user_id.clone());
        avatars.push(
            Box(Modifier::new()
                .offset_left(Dp(offset))
                .border(Dp(1.0), th.surface, Dp(8.0))
                .clip_rounded(Dp(8.0)))
            .child(crate::components::avatar::palette_avatar(
                &store,
                &name,
                entry.avatar_url.as_deref(),
                Dp(16.0),
                &entry.user_id,
            )),
        );
    }
    let mut text_children: Vec<View> = vec![
        ZStack(
            Modifier::new()
                .width(Dp(16.0 + 12.0 * shown.len().saturating_sub(1) as f32))
                .height(Dp(16.0)),
        )
        .with_children(avatars),
    ];
    if overflow > 0 {
        text_children.push(
            Text(format!("+{overflow}"))
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant.with_alpha_f32(0.8)),
        );
    }

    Box(Modifier::new().on_click(move || on_click())).child(
        Box(Modifier::new().padding(Dp(2.0)).clip_rounded(Dp(10.0))).child(
            Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(4.0)))
                .with_children(text_children),
        ),
    )
}

pub fn report_content_dialog(store: Rc<Store>, state: Rc<DialogState>) -> View {
    let th = theme();
    let Some(target) = store.report_target.get() else {
        return super::core::dismiss_dialog(state);
    };
    if target.event_id.is_empty() {
        store.report_target.set(None);
        return super::core::dismiss_dialog(state);
    }
    state.show();
    let reason = remember_with_key(state.key(&format!("reason:{}", target.event_id)), || {
        repose_core::signal(String::new())
    });
    let block_user = remember_with_key(state.key(&format!("block:{}", target.event_id)), || {
        repose_core::signal(false)
    });
    let preview = format::display_preview(&target)
        .chars()
        .take(200)
        .collect::<String>();
    let sender = target.sender.clone();
    let body = Column(Modifier::new().fill_max_width().gap(theme::spacing::MD)).child((
        Surface(
            SurfaceConfig {
                color: th.surface_variant,
                shape_radius: th.shapes.medium,
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
            {
                let sender = sender.clone();
                let preview = preview.clone();
                move || {
                    Column(Modifier::new().padding(theme::spacing::MD)).child((
                        Text(sender)
                            .type_style(th.typography.label_medium)
                            .font_weight(FontWeight::MEDIUM)
                            .color(th.primary)
                            .max_lines(1)
                            .overflow_ellipsize(),
                        Box(Modifier::new().height(theme::spacing::XS)),
                        Text(preview)
                            .type_style(th.typography.body_medium)
                            .max_lines(3)
                            .overflow_ellipsize(),
                    ))
                }
            },
        ),
        Box(Modifier::new().height(theme::spacing::SM)),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            reason.get(),
            {
                let field = reason.clone();
                move |v| field.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("reason_optional")),
                placeholder: Some(l10n::text("why_are_you_reporting_this")),
                single_line: false,
                min_lines: 2,
                max_lines: 4,
                ..Default::default()
            },
        ),
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER))
        .child((
            repose_material::material3::Checkbox(
                block_user.get(),
                {
                    let field = block_user.clone();
                    move |v| field.set(v)
                },
                repose_material::material3::CheckboxConfig::default(),
            ),
            Box(Modifier::new().width(theme::spacing::SM)),
            Icon(Symbols::block)
                .size(Sp(20.0))
                .color(th.on_surface_variant),
            Box(Modifier::new().width(theme::spacing::XS)),
            Text(l10n::text("block_this_user")).type_style(th.typography.body_medium),
        )),
    ));
    let confirm_store = store.clone();
    let reason_confirm = reason.clone();
    let block_confirm = block_user.clone();
    let confirm = Button(
        Modifier::new(),
        move || {
            let Some(event) = confirm_store.report_target.get() else {
                return;
            };
            let _ = confirm_store.commands.send(Command::ReportContent {
                room_id: event.room_id.clone(),
                event_id: event.event_id.clone(),
                reason: reason_confirm.get(),
            });
            if block_confirm.get() {
                let _ = confirm_store.commands.send(Command::IgnoreUser {
                    user_id: event.sender.clone(),
                });
            }
            confirm_store.report_target.set(None);
        },
        ButtonConfig {
            enabled: !reason.get().trim().is_empty() || !block_user.get(),
            container_color: Some(th.error),
            content_color: Some(th.on_error),
            ..Default::default()
        },
        || Text(l10n::text("report")),
    );
    let close: Rc<dyn Fn()> = Rc::new(move || store.report_target.set(None));
    let mut config = super::core::alert_config(close.clone());
    config.icon = Some(Icon(Symbols::flag).size(Sp(24.0)).color(th.secondary));
    let cancel = TextButton(
        Modifier::new(),
        move || close(),
        ButtonConfig::default(),
        || Text(l10n::text("cancel")),
    );
    AlertDialog(
        state,
        Text(l10n::text("report_message")),
        body,
        confirm,
        Some(cancel),
        config,
    )
}

/// Grabber drawn over the banner, with a scrim that keeps it readable.
fn sheet_grabber() -> View {
    Column(
        Modifier::new()
            .fill_max_width()
            .height(Dp(48.0))
            .background_brush(LinearGradient::vertical(
                Color::BLACK.with_alpha_f32(0.35),
                Color::TRANSPARENT,
            ))
            .padding_values(repose_core::PaddingValues {
                top: Dp(10.0),
                ..Default::default()
            })
            .align_items(AlignItems::CENTER),
    )
    .child(Box(Modifier::new()
        .width(Dp(36.0))
        .height(Dp(4.0))
        .clip_rounded(Dp(2.0))
        .background(Color::WHITE.with_alpha_f32(0.9))))
}

/// Wide banner at the top of a profile sheet, resolved through the media store.
fn profile_banner(store: &Store, url: Option<&str>) -> Option<View> {
    let url = url?.trim();
    if !url.starts_with("mxc://") {
        return None;
    }
    let px: u32 = 512;
    if let Some(handle) = store.image_handle(&format!("{url}@{px}")) {
        return Some(
            Image(Modifier::new().fill_max_width().height(Dp(96.0)), handle)
                .image_fit(repose_core::ImageFit::Cover),
        );
    }
    store.request_image(url, px);
    Some(Box(Modifier::new()
        .fill_max_width()
        .height(Dp(96.0))
        .background(theme().surface_container_low)))
}
