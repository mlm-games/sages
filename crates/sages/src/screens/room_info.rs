use std::{future::Future, rc::Rc, sync::Arc};

use repose_core::animation::{AnimationSpec, SpringSpec};
use repose_core::{FontWeight, PaddingValues, TextAlign, prelude::*};
use repose_material::{Icon, Symbol, material3::*};
use repose_ui::{
    scroll::{ScrollArea, remember_scroll_state},
    *,
};
use sages_core::{
    ActionAvailability, ActionPresentation, CoreClient, FfiError, FfiRoomNotificationMode,
    KnockRequestSummary, MemberSummary, RoomDirectoryVisibility, RoomHistoryVisibility,
    RoomJoinRule, RoomPowerLevelChanges, RoomPowerLevels, RoomUpgradeLinks,
};

use super::layout::*;
use crate::components::markdown::rich_text_from_markdown;
use crate::{
    app::show_snackbar,
    components::{
        avatar::{avatar, editable_avatar, shaped_avatar},
        core::{icon_button, pad_hv},
    },
    l10n,
    request::Request,
    store::{Command, Route, Store},
    symbols::Symbols,
};

struct RoomDetails {
    members: Vec<MemberSummary>,
    banned_members: Vec<MemberSummary>,
    knocks: Vec<KnockRequestSummary>,
    mode: Option<FfiRoomNotificationMode>,
    links: Option<RoomUpgradeLinks>,
    directory_visibility: Option<RoomDirectoryVisibility>,
}

#[derive(Clone)]
enum Panel {
    Members,
    Knocks,
    Member(MemberSummary),
    Notifications,
    Permissions,
    PowerLevels,
    Addresses,
    Invite,
    Report,
    Leave,
}

pub fn room_info_screen(store: Rc<Store>, room_id: String) -> View {
    let snapshot = store.room_info.get().filter(|info| info.room_id == room_id);
    let allowed_spaces = remember_with_key(format!("room-info:allowed-spaces:{room_id}"), || {
        signal(Vec::<String>::new())
    });
    let allowed_done =
        remember_with_key(format!("room-info:allowed-spaces-done:{room_id}"), || {
            std::cell::Cell::new(false)
        });
    let allowed_request = remember_with_key(
        format!("room-info:allowed-spaces-request:{room_id}"),
        crate::request::Request::<Vec<String>>::new,
    );
    if !allowed_done.get() && !allowed_request.pending() {
        let room = room_id.clone();
        allowed_request.start(&store, move |client| async move {
            client.room_join_rule_allow_list(room).await
        });
    }
    if let Some(result) = allowed_request.take() {
        allowed_spaces.set(result.map(|value| (*value).clone()).unwrap_or_default());
        allowed_done.set(true);
    }
    let details_reload =
        remember_with_key(format!("room-info:data-reload:{room_id}"), || signal(0u64));
    let refresh = {
        let (store, room) = (store.clone(), room_id.clone());
        let reload = details_reload.clone();
        move || {
            let _ = store.commands.send(Command::LoadRoomInfo {
                room_id: room.clone(),
            });
            reload.set(reload.get() + 1);
        }
    };
    let bar = toolbar(
        &store,
        l10n::text("room_info"),
        vec![
            IconButton(
                Icon(Symbols::refresh).size(Sp(24.0)),
                refresh.clone(),
                IconButtonConfig {
                    enabled: !store.room_info_loading.get(),
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("refresh"))),
        ],
    );
    let Some(snapshot) = snapshot else {
        let body = if store.room_info_loading.get() {
            loading()
        } else {
            error(l10n::text("room_not_found"), refresh)
        };
        return page(bar, body, None);
    };
    let details = remember_with_key(
        format!("room-info:data:{room_id}"),
        Request::<RoomDetails>::new,
    );
    let details_reload_seen =
        remember_with_key(format!("room-info:data-reload-seen:{room_id}"), || {
            std::cell::Cell::new(0u64)
        });
    let reload = details_reload.get();
    if details_reload_seen.get() != reload {
        details_reload_seen.set(reload);
        details.clear();
    }
    let action = remember_with_key(format!("room-info:action:{room_id}"), Request::<bool>::new);
    let action_success = remember_with_key(format!("room-info:action-success:{room_id}"), || {
        signal(None::<&'static str>)
    });
    let action_error = remember_with_key(format!("room-info:action-error:{room_id}"), || {
        signal(None::<&'static str>)
    });
    let dm_verified = remember_with_key(
        format!("room-info:dm-verified:{room_id}"),
        Request::<bool>::new,
    );
    let dm_verified_started =
        remember_with_key(format!("room-info:dm-verified-started:{room_id}"), || {
            std::cell::Cell::new(false)
        });
    let dialog = remember_with_key(format!("room-info:dialog:{room_id}"), DialogState::new);
    let report_sheet_state = remember_with_key(format!("room-info:report-sheet:{room_id}"), || {
        SheetState::new(Dp(480.0))
    });
    let permissions_sheet_state = remember_with_key(
        format!("room-info:permissions-sheet:{room_id}"),
        SheetState::modal,
    );
    let members_sheet_state =
        remember_with_key(format!("room-info:members-sheet:{room_id}"), || {
            SheetState::new(Dp(480.0))
        });
    let member_sheet_state = remember_with_key(format!("room-info:member-sheet:{room_id}"), || {
        SheetState::new(Dp(480.0))
    });
    let notifications_sheet_state = remember_with_key(
        format!("room-info:notifications-sheet:{room_id}"),
        SheetState::modal,
    );
    let power_levels_sheet_state = remember_with_key(
        format!("room-info:power-levels-sheet:{room_id}"),
        SheetState::modal,
    );
    let knocks_sheet_state = remember_with_key(format!("room-info:knocks-sheet:{room_id}"), || {
        SheetState::new(Dp(480.0))
    });
    let addresses_sheet_state = remember_with_key(
        format!("room-info:addresses-sheet:{room_id}"),
        SheetState::modal,
    );
    let alt_edit = remember_with_key(format!("room-info:alt-edit:{room_id}"), || {
        signal(Vec::<String>::new())
    });
    let new_alias = remember_with_key(format!("room-info:new-alias:{room_id}"), || {
        signal(String::new())
    });
    let addresses_reset = remember_with_key(format!("room-info:addresses-reset:{room_id}"), || {
        std::cell::Cell::new(false)
    });
    let join_rule_picker_state =
        remember_with_key(format!("room-info:join-rule-picker:{room_id}"), || {
            SheetState::new(Dp(480.0))
        });
    let pending_join_rule =
        remember_with_key(format!("room-info:pending-join-rule:{room_id}"), || {
            signal(None::<RoomJoinRule>)
        });
    let picked_spaces = remember_with_key(format!("room-info:picked-spaces:{room_id}"), || {
        signal(Vec::<String>::new())
    });
    let decline_target = remember_with_key(format!("room-info:decline-target:{room_id}"), || {
        signal(None::<(String, String)>)
    });
    let decline_reason = remember_with_key(format!("room-info:decline-reason:{room_id}"), || {
        signal(String::new())
    });
    let decline_state = remember_with_key(format!("room-info:decline-dialog:{room_id}"), || {
        DialogState::new()
    });
    let report_category = remember_with_key(format!("room-info:report-category:{room_id}"), || {
        signal(None::<&'static str>)
    });
    let permissions_tab = remember_with_key(format!("room-info:permissions-tab:{room_id}"), || {
        signal(0usize)
    });
    let invite_error = remember_with_key(format!("room-info:invite-error:{room_id}"), || {
        signal(None::<String>)
    });
    let panel = remember_with_key(format!("room-info:panel:{room_id}"), || {
        signal(None::<Panel>)
    });
    let input = remember_with_key(format!("room-info:input:{room_id}"), || {
        signal(String::new())
    });
    let invite_suggestions = remember_with_key(
        format!("room-info:invite-suggestions:{room_id}"),
        Request::<Vec<sages_core::DirectoryUser>>::new,
    );
    let invite_suggestion_list = remember_with_key(
        format!("room-info:invite-suggestions-list:{room_id}"),
        || std::cell::RefCell::new(Vec::<sages_core::DirectoryUser>::new()),
    );
    let invite_last_query =
        remember_with_key(format!("room-info:invite-last-query:{room_id}"), || {
            std::cell::RefCell::new(String::new())
        });
    let invite_space_members = remember_with_key(
        format!("room-info:invite-space-members:{room_id}"),
        Request::<Vec<sages_core::DirectoryUser>>::new,
    );
    let invite_space_members_list = remember_with_key(
        format!("room-info:invite-space-members-list:{room_id}"),
        || std::cell::RefCell::new(Vec::<sages_core::DirectoryUser>::new()),
    );
    let invite_space_loaded =
        remember_with_key(format!("room-info:invite-space-loaded:{room_id}"), || {
            std::cell::RefCell::new(false)
        });
    let invite_space_ready =
        remember_with_key(format!("room-info:invite-space-ready:{room_id}"), || {
            signal(true)
        });
    let name = remember_with_key(format!("room-info:name:{room_id}"), || {
        signal(snapshot.profile.name.clone())
    });
    let topic = remember_with_key(format!("room-info:topic:{room_id}"), || {
        signal(snapshot.profile.topic.clone().unwrap_or_default())
    });
    let seen_profile = remember_with_key(format!("room-info:profile-fields:{room_id}"), || {
        std::cell::RefCell::new((
            snapshot.profile.name.clone(),
            snapshot.profile.topic.clone().unwrap_or_default(),
        ))
    });
    {
        let current = (
            snapshot.profile.name.clone(),
            snapshot.profile.topic.clone().unwrap_or_default(),
        );
        let mut seen = seen_profile.borrow_mut();
        if *seen != current {
            *seen = current.clone();
            name.set(current.0);
            topic.set(current.1);
        }
    }
    let can_invite = allowed(&snapshot.action_state.invite);
    let details_can_invite =
        remember_with_key(format!("room-info:details-can-invite:{room_id}"), || {
            std::cell::Cell::new(can_invite)
        });
    if details_can_invite.get() != can_invite {
        details_can_invite.set(can_invite);
        details.clear();
    }
    if details.value().is_none() && !details.pending() {
        load_details(&store, &details, room_id.clone(), can_invite);
    }
    if let Some(result) = action.take() {
        match result {
            Ok(left) if *left => {
                store.pop_route();
                if matches!(store.current_route(), Some(Route::Room { room_id: id, .. }) if id == room_id)
                {
                    store.pop_route();
                }
            }
            Ok(_) => {
                if let Some(key) = action_success.get() {
                    action_success.set(None);
                    show_snackbar(l10n::text(key));
                }
                if matches!(panel.get(), Some(Panel::Invite)) {
                    invite_error.set(None);
                    dialog.dismiss();
                    panel.set(Some(Panel::Members));
                    members_sheet_state.show();
                }
                refresh();
            }
            Err(message) => {
                let shown = crate::components::core::user_message(&message, action_error.get());
                action_success.set(None);
                action_error.set(None);
                if matches!(panel.get(), Some(Panel::Invite)) {
                    invite_error.set(Some(shown));
                } else {
                    show_snackbar(shown);
                }
            }
        }
    }
    let data = details.value().and_then(Result::ok);
    let select = {
        let (panel, dialog, input) = (panel.clone(), dialog.clone(), input.clone());
        let invite_space_loaded = invite_space_loaded.clone();
        let invite_space_ready = invite_space_ready.clone();
        let sheet = permissions_sheet_state.clone();
        let members_sheet = members_sheet_state.clone();
        let member_sheet = member_sheet_state.clone();
        let notifications_sheet = notifications_sheet_state.clone();
        let power_levels_sheet = power_levels_sheet_state.clone();
        let knocks_sheet = knocks_sheet_state.clone();
        let addresses_sheet = addresses_sheet_state.clone();
        let addresses_reset = addresses_reset.clone();
        let report_category = report_category.clone();
        let report_sheet = report_sheet_state.clone();
        move |next, initial| {
            input.set(initial);
            let is_report = matches!(next, Panel::Report);
            if is_report {
                report_category.set(None);
            }
            if matches!(next, Panel::Invite) {
                *invite_space_loaded.borrow_mut() = false;
                invite_space_ready.set(true);
            }
            let is_permissions = matches!(next, Panel::Permissions);
            let is_power_levels = matches!(next, Panel::PowerLevels);
            let is_members = matches!(next, Panel::Members);
            let is_member = matches!(next, Panel::Member(_));
            let is_notifications = matches!(next, Panel::Notifications);
            let is_knocks = matches!(next, Panel::Knocks);
            let is_addresses = matches!(next, Panel::Addresses);
            if is_addresses {
                addresses_reset.set(true);
            }
            panel.set(Some(next));
            dialog.dismiss();
            sheet.dismiss();
            members_sheet.dismiss();
            member_sheet.dismiss();
            notifications_sheet.dismiss();
            power_levels_sheet.dismiss();
            knocks_sheet.dismiss();
            addresses_sheet.dismiss();
            report_sheet.dismiss();
            if is_report {
                report_sheet.show();
            } else if is_permissions {
                sheet.show();
            } else if is_members {
                members_sheet.show();
            } else if is_member {
                member_sheet.show();
            } else if is_notifications {
                notifications_sheet.show();
            } else if is_power_levels {
                power_levels_sheet.show();
            } else if is_knocks {
                knocks_sheet.show();
            } else if is_addresses {
                addresses_sheet.show();
            } else {
                dialog.show();
            }
        }
    };
    let profile = &snapshot.profile;
    let can_edit_avatar = allowed(&snapshot.action_state.edit_avatar);
    let photo = shaped_avatar(
        &store,
        &profile.name,
        profile.avatar_url.as_deref(),
        Dp(80.0),
        theme().shapes.large,
        theme().primary_container,
        theme().on_primary_container,
    );
    let photo = if profile
        .avatar_url
        .as_deref()
        .is_some_and(|url| url.starts_with("mxc://"))
    {
        let view_store = store.clone();
        let view_url = profile.avatar_url.clone().expect("mxc avatar");
        let view_name = profile.name.clone();
        Box(Modifier::new()
            .clip_rounded(theme().shapes.large)
            .clickable()
            .on_click(move || {
                view_store
                    .avatar_viewer
                    .set(Some((view_url.clone(), view_name.clone())));
            }))
        .child(photo)
    } else {
        photo
    };
    let photo = if can_edit_avatar {
        let store = store.clone();
        let (room, action) = (room_id.clone(), action.clone());
        let (success, error) = (action_success.clone(), action_error.clone());
        editable_avatar(photo, Dp(80.0), move || {
            pick_avatar(
                store.clone(),
                action.clone(),
                room.clone(),
                success.clone(),
                error.clone(),
            )
        })
    } else {
        photo
    };
    let lock = profile
        .is_encrypted
        .then(|| {
            Icon(Symbols::lock_filled)
                .size(Sp(20.0))
                .color(theme().primary)
                .semantics(Semantics::new(Role::Image).with_label(l10n::text("encrypted")))
        })
        .unwrap_or_else(|| Box(Modifier::new()));
    let mut header = vec![
        photo,
        Box(Modifier::new().height(Dp(12.0))),
        Row(Modifier::new().gap(Dp(6.0)).align_items(AlignItems::CENTER)).child((
            Text(profile.name.clone())
                .type_style(theme().typography.headline_small)
                .text_align(TextAlign::Center)
                .max_lines(2)
                .overflow_ellipsize(),
            lock,
        )),
    ];
    if let Some(alias) = &profile.canonical_alias {
        header.push(
            Text(alias.clone())
                .type_style(theme().typography.body_medium)
                .color(theme().on_surface_variant)
                .text_align(TextAlign::Center),
        );
    }
    if let Some(topic) = &profile.topic {
        header.push(Box(Modifier::new().height(Dp(8.0))));
        header.push(
            Text(topic.clone())
                .type_style(theme().typography.body_small)
                .color(theme().on_surface_variant)
                .text_align(TextAlign::Center)
                .max_lines(3)
                .overflow_ellipsize()
                .modifier(Modifier::new().padding_values(crate::components::core::pad_h(Dp(32.0)))),
        );
    }
    let mut items = vec![
        Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    top: Dp(24.0),
                    bottom: Dp(24.0),
                    ..PaddingValues::default()
                })
                .align_items(AlignItems::CENTER),
        )
        .with_children(header),
    ];
    if let Some(links) = data.as_ref().and_then(|data| data.links.as_ref()) {
        for (target, title, body) in links
            .successor
            .as_ref()
            .map(|link| (&link.room_id, "go_to_new_room", link.reason.clone()))
            .into_iter()
            .chain(
                links
                    .predecessor
                    .as_ref()
                    .map(|link| (&link.room_id, "open_previous_room", None)),
            )
        {
            let (target, store) = (target.clone(), store.clone());
            let button_key = title;
            let heading = if title == "go_to_new_room" {
                l10n::text("this_room_has_been_upgraded")
            } else {
                l10n::text("upgraded_from_another_room")
            };
            items.push(Surface(
                SurfaceConfig {
                    modifier: Modifier::new()
                        .fill_max_width()
                        .padding_values(crate::components::core::pad_hv(Dp(12.0), Dp(4.0))),
                    color: theme().surface_container_low,
                    shape_radius: theme().shapes.medium,
                    ..Default::default()
                },
                move || {
                    let mut children = vec![
                        Text(heading.clone())
                            .type_style(theme().typography.title_small)
                            .font_weight(FontWeight::MEDIUM),
                    ];
                    if let Some(body) = &body {
                        children.push(Box(Modifier::new().height(Dp(4.0))));
                        children.push(
                            Text(body.clone())
                                .type_style(theme().typography.body_small)
                                .color(theme().on_surface),
                        );
                    }
                    children.push(Box(Modifier::new().height(Dp(8.0))));
                    children.push(TextButton(
                        Modifier::new().align_self(AlignSelf::START),
                        {
                            let target = target.clone();
                            let store = store.clone();
                            move || store.open_room(&target, None)
                        },
                        ButtonConfig::default(),
                        || Text(l10n::text(button_key)),
                    ));
                    Column(Modifier::new().fill_max_width().padding(Dp(12.0)))
                        .with_children(children)
                },
            ));
        }
    }
    if let Some(entry) = store
        .rooms
        .with(|rooms| rooms.iter().find(|entry| entry.room_id == room_id).cloned())
    {
        let fav = toggle_tag(
            &store,
            &room_id,
            "favourite_room",
            if entry.is_favourite {
                Symbols::star_filled
            } else {
                Symbols::star
            },
            entry.is_favourite,
            true,
        );
        let low = toggle_tag(
            &store,
            &room_id,
            "low_priority",
            if entry.is_low_priority {
                Symbols::arrow_downward
            } else {
                Symbols::remove
            },
            entry.is_low_priority,
            false,
        );
        items.push(
            Row(Modifier::new()
                .fill_max_width()
                .justify_content(JustifyContent::CENTER)
                .gap(Dp(8.0))
                .padding_values(crate::components::core::pad_hv(Dp(12.0), Dp(8.0))))
            .child((fav, low)),
        );
    }

    if profile.is_dm
        && profile.is_encrypted
        && let Some(peer) = data
            .as_ref()
            .and_then(|data| data.members.iter().find(|member| !member.is_me))
    {
        let user = peer.user_id.clone();
        let label = peer
            .display_name
            .clone()
            .unwrap_or_else(|| profile.name.clone());
        let verifying_now = store.verification.get().is_some();
        let seen_verifying = remember_with_key(format!("room-info:verifying:{room_id}"), || {
            std::cell::Cell::new(verifying_now)
        });
        if seen_verifying.get() != verifying_now {
            seen_verifying.set(verifying_now);
            if !verifying_now && !dm_verified.pending() {
                dm_verified_started.set(false);
                dm_verified.clear();
            }
        }
        if !dm_verified_started.replace(true) && !dm_verified.pending() {
            let verify_user = user.clone();
            dm_verified.start(&store, move |client| async move {
                Ok(client.is_user_verified(verify_user).await)
            });
        }
        let verified = dm_verified
            .value()
            .and_then(Result::ok)
            .map(|rc| *rc)
            .unwrap_or(false);
        if verified {
            items.push(group(vec![setting_surface(
                setting_content(
                    Icon(Symbols::verified_user_filled)
                        .size(Sp(24.0))
                        .color(repose_core::Color(0x4C, 0xAF, 0x50, 0xFF)),
                    l10n::text("verified"),
                    None,
                    None,
                ),
                false,
                || {},
            )]));
        } else {
            let start = store.clone();
            items.push(group(vec![settings_action(
                "verify_user",
                Some(label),
                Symbols::verified_user_filled,
                Some("start"),
                true,
                move || {
                    let _ = start.commands.send(Command::Verify {
                        user: user.clone(),
                        device: None,
                        incoming: None,
                    });
                },
            )]));
        }
    }

    let mut editors = Vec::new();
    for (key, field_state, enabled, is_name) in [
        (
            "room_name",
            &name,
            allowed(&snapshot.action_state.edit_name),
            true,
        ),
        (
            "topic",
            &topic,
            allowed(&snapshot.action_state.edit_topic),
            false,
        ),
    ] {
        if enabled {
            let value = field_state.get();
            let (room, action, store) = (room_id.clone(), action.clone(), store.clone());
            let (success, error) = (action_success.clone(), action_error.clone());
            let save = value.trim().to_owned();
            let can_save = !save.is_empty() && !action.pending();
            editors.push(
                Column(Modifier::new().fill_max_width().gap(Dp(8.0))).child((
                    field(key, field_state),
                    Button(
                        Modifier::new().fill_max_width(),
                        move || {
                            let (room, value) = (room.clone(), save.clone());
                            perform_msg(
                                &store,
                                &action,
                                &success,
                                &error,
                                Some(if is_name {
                                    "room_name_updated"
                                } else {
                                    "topic_updated"
                                }),
                                Some(if is_name {
                                    "failed_to_update_name"
                                } else {
                                    "failed_to_update_topic"
                                }),
                                move |core| async move {
                                    if is_name {
                                        core.set_room_name(room, value).await?;
                                    } else {
                                        let rich = rich_text_from_markdown(&value);
                                        core.set_room_topic(room, rich.plain, rich.html).await?;
                                    }
                                    Ok(false)
                                },
                            );
                        },
                        ButtonConfig {
                            enabled: can_save,
                            ..Default::default()
                        },
                        || Text(l10n::text("save")),
                    ),
                )),
            );
        }
    }
    if !editors.is_empty() {
        items.push(group(editors));
    }
    if can_edit_avatar && profile.avatar_url.is_some() {
        let (store, action, room) = (store.clone(), action.clone(), room_id.clone());
        let (success, error) = (action_success.clone(), action_error.clone());
        items.push(group(vec![settings_action(
            "profile_remove_photo",
            None,
            Symbols::delete,
            None,
            !action.pending(),
            move || {
                let room = room.clone();
                perform_msg(
                    &store,
                    &action,
                    &success,
                    &error,
                    Some("avatar_updated"),
                    Some("failed_to_update_avatar"),
                    move |core| async move {
                        core.remove_room_avatar(room).await?;
                        Ok(false)
                    },
                );
            },
        )]));
    }
    let parents = store.parent_spaces.get();
    if let Some(parents) = parents.get(&room_id).filter(|parents| !parents.is_empty()) {
        items.push(group(
            parents
                .iter()
                .map(|parent| {
                    let (store, space) = (store.clone(), parent.space_id.clone());
                    let title = parent.name.clone().unwrap_or_else(|| space.clone());
                    let pic = avatar(
                        &store,
                        &title,
                        parent.avatar_url.as_deref(),
                        Dp(36.0),
                        theme().primary_container,
                        theme().on_primary_container,
                    );
                    setting_surface(
                        setting_content(
                            pic,
                            title.clone(),
                            None,
                            Some(setting_icon(Symbols::keyboard_arrow_right)),
                        ),
                        true,
                        move || {
                            store.push_route(Route::SpaceDetail {
                                space_id: space.clone(),
                                name: title.clone(),
                            })
                        },
                    )
                })
                .collect(),
        ));
    }
    let mode = data.as_ref().and_then(|details| details.mode.as_ref());
    let privacy = store.room_privacy(&room_id);
    let defaults = store.settings.get();
    let members_count = data
        .as_ref()
        .map(|details| details.members.len())
        .unwrap_or_else(|| profile.member_count as usize);
    let mut room_options = vec![nav_row(
        "members_room",
        Some(l10n::text_with("n_members", &[&members_count.to_string()])),
        Symbols::group,
        {
            let select = select.clone();
            move || select(Panel::Members, String::new())
        },
    )];
    if can_invite {
        room_options.push(nav_row(
            "knock_requests",
            Some(
                data.as_ref()
                    .map(|data| data.knocks.len())
                    .filter(|count| *count != 0)
                    .map(|count| format!("{count} pending"))
                    .unwrap_or_else(|| l10n::text("no_pending_requests")),
            ),
            Symbols::how_to_reg,
            {
                let select = select.clone();
                move || select(Panel::Knocks, String::new())
            },
        ));
    }
    room_options.push(nav_row(
        "notifications",
        Some(l10n::text(mode.map(mode_key).unwrap_or("default"))),
        Symbols::notifications,
        {
            let select = select.clone();
            move || select(Panel::Notifications, String::new())
        },
    ));
    room_options.push(privacy_row(
        &store,
        &room_id,
        "read_receipts",
        Symbols::visibility,
        privacy.read_receipts,
        defaults.send_read_receipts,
        |privacy, value| privacy.read_receipts = Some(value),
    ));
    room_options.push(privacy_row(
        &store,
        &room_id,
        "typing_indicators",
        Symbols::text_fields,
        privacy.typing,
        defaults.send_typing_indicators,
        |privacy, value| privacy.typing = Some(value),
    ));
    if privacy.typing.is_some() || privacy.read_receipts.is_some() {
        let (store, room) = (store.clone(), room_id.clone());
        room_options.push(settings_action(
            "room_privacy_reset",
            None,
            Symbols::refresh,
            Some("reset"),
            true,
            move || {
                store.update_room_privacy(&room, |privacy| *privacy = Default::default());
            },
        ));
    }
    for (key, icon, route) in [
        (
            "setting_chat_wallpaper",
            Symbols::wallpaper,
            Route::RoomWallpaper {
                room_id: room_id.clone(),
            },
        ),
        (
            "media_files",
            Symbols::photo_library,
            Route::MediaGallery {
                room_id: room_id.clone(),
            },
        ),
        (
            "image_packs",
            Symbols::collections_bookmark,
            Route::ImagePackEditor {
                room_id: room_id.clone(),
            },
        ),
    ] {
        let store = store.clone();
        room_options.push(nav_row(key, None, icon, move || {
            store.push_route(route.clone())
        }));
    }
    items.push(group(room_options));
    let can_manage = allowed(&snapshot.action_state.manage_settings);
    if profile.is_encrypted || can_manage {
        items.push(room_section("security_and_access"));
        let mut security = Vec::new();
        if profile.is_encrypted {
            security.push(info_row(
                "encryption",
                l10n::text("enabled"),
                Symbols::lock_filled,
            ));
        } else {
            security.push(settings_action(
                "encryption",
                Some(l10n::text("not_enabled")),
                Symbols::lock_open,
                Some("enable"),
                !action.pending(),
                {
                    let st = store.clone();
                    let act = action.clone();
                    let success = action_success.clone();
                    let error = action_error.clone();
                    let room_click = room_id.clone();
                    move || {
                        let room = room_click.clone();
                        perform_msg(
                            &st,
                            &act,
                            &success,
                            &error,
                            Some("encryption_enabled"),
                            Some("failed_to_enable_encryption"),
                            move |core| async move {
                                core.enable_room_encryption(room).await?;
                                Ok(false)
                            },
                        );
                    }
                },
            ));
        }
        if can_manage {
            let join_rule = snapshot.join_rule.clone();
            let rules = [
                RoomJoinRule::Public,
                RoomJoinRule::Invite,
                RoomJoinRule::Knock,
                RoomJoinRule::Restricted,
                RoomJoinRule::KnockRestricted,
            ];
            let join_options: Vec<(String, bool)> = rules
                .iter()
                .map(|rule| (join_rule_display(rule), join_rule.as_ref() == Some(rule)))
                .collect();
            let current = match join_rule.as_ref() {
                Some(rule) => join_rule_subtitle(rule, allowed_spaces.get().len()),
                None => l10n::text("unknown"),
            };
            let selected_rules = rules.to_vec();
            let st = store.clone();
            let room = room_id.clone();
            let action_join = action.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            let pending_join_rule = pending_join_rule.clone();
            let picked_spaces = picked_spaces.clone();
            let picker_state = join_rule_picker_state.clone();
            let allowed_spaces = allowed_spaces.clone();
            security.push(dropdown_row(
                "who_can_join",
                Symbols::meeting_room,
                current,
                join_options,
                !action.pending(),
                Rc::new(move |index| {
                    let rule = selected_rules[index].clone();
                    if matches!(
                        rule,
                        RoomJoinRule::Restricted | RoomJoinRule::KnockRestricted
                    ) {
                        picked_spaces.set(allowed_spaces.get().clone());
                        pending_join_rule.set(Some(rule));
                        picker_state.show();
                        return;
                    }
                    let (st, room, action) = (st.clone(), room.clone(), action_join.clone());
                    let (success, error) = (success.clone(), error.clone());
                    perform_msg(
                        &st,
                        &action,
                        &success,
                        &error,
                        Some("join_rule_updated"),
                        Some("failed_to_update_join_rule"),
                        move |core| {
                            let (room, rule) = (room.clone(), rule.clone());
                            Box::pin(async move {
                                core.set_room_join_rule(room, rule, vec![]).await?;
                                Ok(false)
                            })
                        },
                    );
                }),
            ));

            let history = snapshot.history_visibility.clone();
            let visibilities = [
                RoomHistoryVisibility::WorldReadable,
                RoomHistoryVisibility::Shared,
                RoomHistoryVisibility::Joined,
                RoomHistoryVisibility::Invited,
            ];
            let history_options: Vec<(String, bool)> = visibilities
                .iter()
                .map(|value| {
                    (
                        history_visibility_display(value),
                        history.as_ref() == Some(value),
                    )
                })
                .collect();
            let current = history
                .as_ref()
                .map(history_visibility_room_display)
                .unwrap_or_else(|| l10n::text("unknown"));
            let selected_visibilities = visibilities.to_vec();
            let st = store.clone();
            let room = room_id.clone();
            let action_history = action.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            security.push(dropdown_row(
                "message_history",
                Symbols::history,
                current,
                history_options,
                !action.pending(),
                Rc::new(move |index| {
                    let visibility = selected_visibilities[index].clone();
                    let (st, room, action) = (st.clone(), room.clone(), action_history.clone());
                    let (success, error) = (success.clone(), error.clone());
                    perform_msg(
                        &st,
                        &action,
                        &success,
                        &error,
                        Some("history_visibility_updated"),
                        Some("failed_to_update_history_visibility"),
                        move |core| {
                            let (room, visibility) = (room.clone(), visibility.clone());
                            Box::pin(async move {
                                core.set_room_history_visibility(room, visibility).await?;
                                Ok(false)
                            })
                        },
                    );
                }),
            ));

            let directory = data
                .as_ref()
                .and_then(|data| data.directory_visibility.clone());
            let is_public = matches!(directory, Some(RoomDirectoryVisibility::Public));
            let st = store.clone();
            let room = room_id.clone();
            let action_directory = action.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            security.push(room_switch(
                "listed_in_room_directory",
                Symbols::public,
                None,
                is_public,
                !action.pending(),
                move |checked| {
                    let visibility = if checked {
                        RoomDirectoryVisibility::Public
                    } else {
                        RoomDirectoryVisibility::Private
                    };
                    let (st, room, action) = (st.clone(), room.clone(), action_directory.clone());
                    let (success, error) = (success.clone(), error.clone());
                    perform_msg(
                        &st,
                        &action,
                        &success,
                        &error,
                        Some("visibility_updated"),
                        Some("failed_to_update_visibility"),
                        move |core| {
                            let (room, visibility) = (room.clone(), visibility.clone());
                            Box::pin(async move {
                                core.set_room_directory_visibility(room, visibility).await?;
                                Ok(false)
                            })
                        },
                    );
                },
            ));
        }
        items.push(group(security));
    }
    if can_manage {
        items.push(room_section("permissions"));
        let level = store
            .active_user_id()
            .and_then(|user| snapshot.power_levels.users.get(&user).copied())
            .unwrap_or(snapshot.power_levels.users_default);
        let mut permissions = vec![info_row("your_role", role_name(level), Symbols::badge)];
        let select_permissions = select.clone();
        permissions.push(nav_row(
            "room_permissions_section",
            Some(l10n::text("configure_what_each_role_can_do")),
            Symbols::admin_panel_settings,
            move || select_permissions(Panel::Permissions, String::new()),
        ));
        let select_members = select.clone();
        permissions.push(nav_row(
            "manage_roles",
            Some(l10n::text("change_member_power_levels")),
            Symbols::shield,
            move || select_members(Panel::PowerLevels, String::new()),
        ));
        let alias = profile.canonical_alias.clone().unwrap_or_default();
        let select_alias = select.clone();
        let alias_detail = profile
            .canonical_alias
            .clone()
            .unwrap_or_else(|| l10n::text("no_primary_address"));
        permissions.push(nav_row(
            "room_addresses",
            Some(alias_detail),
            Symbols::edit,
            move || select_alias(Panel::Addresses, alias.clone()),
        ));
        items.push(group(permissions));
    }
    let shortcut_supported = crate::platform::home_screen_shortcut_supported();
    let bubble_supported = cfg!(target_os = "android");
    if shortcut_supported || bubble_supported {
        items.push(room_section("shortcuts"));
        let shortcut_title = if profile.name.is_empty() {
            room_id.clone()
        } else {
            profile.name.clone()
        };
        let mut shortcuts: Vec<View> = Vec::new();
        if shortcut_supported {
            let shortcut_room = room_id.clone();
            let shortcut_label = shortcut_title.clone();
            let shortcut_store = store.clone();
            shortcuts.push(settings_action(
                "add_to_home_screen",
                Some(l10n::text("create_a_launcher_shortcut_for_this_room")),
                Symbols::home,
                None,
                true,
                move || {
                    let avatar = shortcut_store.room_avatar_bytes(&shortcut_room);
                    let Some(key) = shortcut_store.notification_key(&shortcut_room, None) else {
                        return;
                    };
                    match crate::platform::add_home_screen_shortcut(
                        &shortcut_label,
                        &key,
                        avatar.as_deref(),
                    ) {
                        Ok(()) => show_snackbar(l10n::text("shortcut_added")),
                        Err(message) if !message.is_empty() => show_snackbar(message),
                        Err(_) => show_snackbar(l10n::text("unable_to_add_shortcut")),
                    }
                },
            ));
        }
        if bubble_supported {
            let bubble_room = room_id.clone();
            let bubble_store = store.clone();
            shortcuts.push(settings_action(
                "open_in_bubble",
                None,
                Symbols::chat_bubble,
                None,
                true,
                move || {
                    let avatar = bubble_store.room_avatar_bytes(&bubble_room);
                    let Some(key) = bubble_store.notification_key(&bubble_room, None) else {
                        return;
                    };
                    if !crate::platform::open_room_in_bubble(
                        &shortcut_title,
                        &key,
                        avatar.as_deref(),
                    ) {
                        show_snackbar(l10n::text("bubble_unavailable"));
                    }
                },
            ));
        }
        items.push(group(shortcuts));
    }
    items.push(room_section("advanced"));
    let show_advanced =
        remember_with_key(format!("room-info:advanced:{room_id}"), || signal(false));
    let mut advanced = Vec::new();
    let toggle_advanced = show_advanced.clone();
    advanced.push(nav_row(
        if show_advanced.get() {
            "hide_advanced"
        } else {
            "show_advanced"
        },
        None,
        if show_advanced.get() {
            Symbols::expand_less
        } else {
            Symbols::expand_more
        },
        move || toggle_advanced.set(!toggle_advanced.get()),
    ));
    if show_advanced.get() {
        advanced.push(info_row(
            "room_version",
            profile
                .room_version
                .clone()
                .unwrap_or_else(|| l10n::text("unknown")),
            Symbols::info,
        ));
        advanced.push(copy_row("room_id", room_id.clone(), Symbols::tag));
        if let Some(alias) = profile.canonical_alias.clone() {
            advanced.push(copy_row("primary_address", alias, Symbols::alternate_email));
        }
        if !profile.alt_aliases.is_empty() {
            advanced.push(info_row(
                "alternative_addresses",
                profile.alt_aliases.len().to_string(),
                Symbols::link,
            ));
        }
    }
    items.push(group(advanced));
    items.push(Box(Modifier::new().height(Dp(16.0))));
    let mut danger = Vec::new();
    danger.push(danger_row("report_this_room", Symbols::report, true, {
        let select = select.clone();
        move || select(Panel::Report, String::new())
    }));
    let leave_key = if profile.is_dm {
        "end_conversation"
    } else {
        "leave_room_action"
    };
    danger.push(danger_row(
        leave_key,
        Symbols::exit_to_app,
        !action.pending(),
        {
            let select = select.clone();
            move || select(Panel::Leave, String::new())
        },
    ));
    items.push(group(danger));
    items.push(Box(Modifier::new().height(Dp(16.0))));
    let frame = page(
        bar,
        scrolling(
            &format!("room-info:scroll:{room_id}"),
            Column(Modifier::new().fill_max_width()).with_children(items),
        ),
        None,
    );
    let Some(panel_type) = panel.get() else {
        return stacked(
            frame,
            crate::components::avatar::avatar_viewer_overlay(store.clone()),
        );
    };
    let submit = |label: &str,
                  enabled,
                  success_key,
                  error_key,
                  task: Arc<dyn Fn(Arc<CoreClient>) -> Job + Send + Sync>| {
        let (store, action, dialog) = (store.clone(), action.clone(), dialog.clone());
        let (success, error) = (action_success.clone(), action_error.clone());
        button(l10n::text(label), enabled && !action.pending(), move || {
            let task = task.clone();
            if perform_msg(
                &store,
                &action,
                &success,
                &error,
                success_key,
                error_key,
                move |core| task(core),
            ) {
                dialog.dismiss();
            }
        })
    };
    let submit_with_icon =
        |label: &str,
         icon,
         enabled,
         success_key,
         error_key,
         task: Arc<dyn Fn(Arc<CoreClient>) -> Job + Send + Sync>| {
            let (store, action, dialog) = (store.clone(), action.clone(), dialog.clone());
            let (success, error) = (action_success.clone(), action_error.clone());
            super::layout::button_with_icon(
                l10n::text(label),
                icon,
                enabled && !action.pending(),
                move || {
                    let task = task.clone();
                    if perform_msg(
                        &store,
                        &action,
                        &success,
                        &error,
                        success_key,
                        error_key,
                        move |core| task(core),
                    ) {
                        dialog.dismiss();
                    }
                },
            )
        };
    let no_button = || Box(Modifier::new());
    let is_permissions = matches!(&panel_type, Panel::Permissions);
    let is_power_levels = matches!(&panel_type, Panel::PowerLevels);
    let is_report = matches!(&panel_type, Panel::Report);
    let is_members = matches!(&panel_type, Panel::Members);
    let is_member = matches!(&panel_type, Panel::Member(_));
    let member_details_ready =
        remember_with_key(format!("room-info:member-details-ready:{room_id}"), || {
            std::cell::Cell::new(false)
        });
    let ready_member =
        remember_with_key(format!("room-info:member-details-member:{room_id}"), || {
            std::cell::RefCell::new(None::<String>)
        });
    let current_member = match &panel_type {
        Panel::Member(member) => Some(member.user_id.as_str()),
        _ => None,
    };
    if ready_member.borrow().as_deref() != current_member {
        *ready_member.borrow_mut() = current_member.map(str::to_owned);
        member_details_ready.set(false);
    }
    let active_member =
        remember_with_key(format!("room-info:member-details-active:{room_id}"), || {
            std::cell::RefCell::new(None::<String>)
        });
    if let Some(current) = current_member {
        if active_member.borrow().as_deref() != Some(current) {
            let previous = active_member.borrow().clone();
            if let Some(previous) = previous {
                crate::components::message_sheets::clear_member_action_requests(&format!(
                    "room:member:{room_id}:{previous}"
                ));
            }
            *active_member.borrow_mut() = Some(current.to_owned());
        }
    }
    if let Some(member_id) = active_member.borrow().clone() {
        let key = format!("room:member:{room_id}:{member_id}");
        let still_same = current_member == Some(member_id.as_str());
        let done_select = select.clone();
        let done_refresh = refresh.clone();
        let on_done: Rc<dyn Fn()> = Rc::new(move || {
            done_refresh();
            if still_same {
                done_select(Panel::Members, String::new());
            }
        });
        crate::components::message_sheets::poll_member_action_key(&store, &key, Some(&on_done));
    }
    if !is_member {
        member_details_ready.set(false);
    } else if member_sheet_state.current_anchor() == SheetAnchor::Expanded {
        member_details_ready.set(true);
    }
    let member_details_ready = member_details_ready.get();
    let is_notifications = matches!(&panel_type, Panel::Notifications);
    let is_knocks = matches!(&panel_type, Panel::Knocks);
    let is_addresses = matches!(&panel_type, Panel::Addresses);
    let panel_icon = match &panel_type {
        Panel::Invite => Some(Symbols::person_add),
        Panel::Leave => Some(Symbols::warning),
        _ => None,
    };
    let (title, body, confirm) = match panel_type {
        Panel::Members => {
            #[derive(Clone)]
            enum MemberRow {
                Member(Rc<MemberSummary>),
                BannedHeader(usize),
                Loading,
            }
            let pending = details.pending();
            let rows_cache = remember_with_key(format!("room-info:member-rows:{room_id}"), || {
                std::cell::RefCell::new(None::<(Option<Rc<RoomDetails>>, bool, Rc<Vec<MemberRow>>)>)
            });
            let rows: Rc<Vec<MemberRow>> = {
                let mut slot = rows_cache.borrow_mut();
                let same = slot.as_ref().is_some_and(|(source, cached_pending, _)| {
                    *cached_pending == pending
                        && match (source, &data) {
                            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                            (None, None) => true,
                            _ => false,
                        }
                });
                if same {
                    slot.as_ref().unwrap().2.clone()
                } else {
                    let mut next: Vec<MemberRow> = Vec::new();
                    if let Some(data) = &data {
                        let mut members: Vec<Rc<MemberSummary>> =
                            data.members.iter().cloned().map(Rc::new).collect();
                        members.sort_by(|a, b| sages_core::member_display_order(a, b));
                        next.extend(members.into_iter().map(MemberRow::Member));
                        if !data.banned_members.is_empty() {
                            next.push(MemberRow::BannedHeader(data.banned_members.len()));
                            let mut banned: Vec<Rc<MemberSummary>> =
                                data.banned_members.iter().cloned().map(Rc::new).collect();
                            banned.sort_by(|a, b| sages_core::member_display_order(a, b));
                            next.extend(banned.into_iter().map(MemberRow::Member));
                        }
                    }
                    if pending {
                        next.push(MemberRow::Loading);
                    }
                    let built = Rc::new(next);
                    *slot = Some((data.clone(), pending, built.clone()));
                    built
                }
            };
            use repose_ui::lazy::MeasuredLazyColumn;
            use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
            use std::hash::{Hash, Hasher};
            let list_state = remember_with_key(
                format!("room-info:member-list-state:{room_id}"),
                LazyColumnState::new,
            );
            let (row_store, row_snapshot, row_select) =
                (store.clone(), snapshot.clone(), select.clone());
            let max_height =
                (repose_core::locals::get_window_container_height() * 0.8 - 64.0).max(160.0);
            let body = MeasuredLazyColumn(
                (*rows).clone(),
                |row: &MemberRow| {
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    match row {
                        MemberRow::Member(member) => member.user_id.hash(&mut hasher),
                        MemberRow::BannedHeader(count) => count.hash(&mut hasher),
                        MemberRow::Loading => "loading".hash(&mut hasher),
                    }
                    hasher.finish()
                },
                move |row: MemberRow, _index: usize| match row {
                    MemberRow::Member(member) => {
                        member_entry(&row_store, &row_snapshot, &row_select, &member)
                    }
                    MemberRow::BannedHeader(count) => {
                        Text(l10n::text_count("banned_count", count as u64))
                            .type_style(theme().typography.label_medium)
                            .color(theme().error)
                            .modifier(Modifier::new().padding_values(PaddingValues {
                                left: Dp(16.0),
                                right: Dp(16.0),
                                top: Dp(8.0),
                                bottom: Dp(8.0),
                                ..PaddingValues::default()
                            }))
                    }
                    MemberRow::Loading => LinearProgressIndicator(
                        None,
                        LinearProgressIndicatorConfig {
                            modifier: Modifier::new().fill_max_width(),
                            ..Default::default()
                        },
                    ),
                },
                LazyColumnConfig {
                    state: list_state,
                    modifier: Modifier::new().fill_max_width().height(Dp(max_height)),
                    ..Default::default()
                },
            );
            ("members_room", body, no_button())
        }
        Panel::Member(member) => {
            let ready = member_details_ready;
            let target = crate::components::message_sheets::RoomMemberTarget::new(
                room_id.clone(),
                member.user_id.clone(),
                member.display_name.clone(),
                member.avatar_url.clone(),
                member.membership.clone(),
            );
            let done_select = select.clone();
            let done_refresh = refresh.clone();
            let on_done: Rc<dyn Fn()> = Rc::new(move || {
                done_refresh();
                done_select(Panel::Members, String::new());
            });
            (
                "people",
                crate::components::message_sheets::room_member_body(
                    store.clone(),
                    target,
                    ready,
                    Some(on_done),
                    None,
                ),
                no_button(),
            )
        }
        Panel::Knocks => {
            let mut entries = Vec::new();
            for knock in data.as_ref().into_iter().flat_map(|data| &data.knocks) {
                let display = knock
                    .display_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| knock.user_id.clone());
                let accept = {
                    let (room, user) = (room_id.clone(), knock.user_id.clone());
                    submit_with_icon(
                        "accept",
                        Symbols::check,
                        true,
                        Some("knock_request_accepted"),
                        Some("failed_to_accept_knock_request"),
                        Arc::new(move |core| {
                            let (room, user) = (room.clone(), user.clone());
                            Box::pin(async move {
                                core.accept_knock_request(room, user).await?;
                                Ok(false)
                            })
                        }),
                    )
                };
                let decline = {
                    let decline_target = decline_target.clone();
                    let decline_reason = decline_reason.clone();
                    let decline_state = decline_state.clone();
                    let user = knock.user_id.clone();
                    let label = display.clone();
                    OutlinedButton(
                        Modifier::new(),
                        move || {
                            decline_reason.set(String::new());
                            decline_target.set(Some((user.clone(), label.clone())));
                            decline_state.show();
                        },
                        ButtonConfig {
                            enabled: !action.pending(),
                            content_padding: Some(ButtonDefaults::ICON_CONTENT_PADDING),
                            ..Default::default()
                        },
                        move || {
                            Row(Modifier::new()
                                .gap(ButtonDefaults::ICON_SPACING)
                                .align_items(AlignItems::CENTER))
                            .child((
                                Icon(Symbols::close).size(Sp(18.0)),
                                Text(l10n::text("decline").to_string()).single_line(),
                            ))
                        },
                    )
                };
                let th = theme();
                let mut lines: Vec<View> = vec![
                    Text(display.clone())
                        .type_style(th.typography.body_large)
                        .max_lines(1)
                        .overflow_ellipsize(),
                    Text(knock.user_id.clone())
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ];
                if let Some(reason) = knock
                    .reason
                    .clone()
                    .filter(|reason| !reason.trim().is_empty())
                {
                    lines.push(Box(Modifier::new().height(Dp(4.0))));
                    lines.push(Text(reason).type_style(th.typography.body_small));
                }
                entries.push(
                    Row(Modifier::new()
                        .fill_max_width()
                        .padding_values(PaddingValues {
                            left: Dp(16.0),
                            right: Dp(16.0),
                            top: Dp(8.0),
                            bottom: Dp(8.0),
                        })
                        .align_items(AlignItems::CENTER)
                        .gap(Dp(8.0)))
                    .child((
                        crate::components::avatar::palette_avatar(
                            &store,
                            &display,
                            knock.avatar_url.as_deref(),
                            Dp(36.0),
                            &knock.user_id,
                        ),
                        Column(Modifier::new().weight(1.0)).with_children(lines),
                        Row(Modifier::new().gap(Dp(8.0))).child((decline, accept)),
                    )),
                );
                entries.push(HorizontalDivider(Default::default()));
            }
            let knocks_body = if entries.is_empty() {
                Box(Modifier::new()
                    .fill_max_width()
                    .weight(1.0)
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(
                    Text(l10n::text("no_pending_knock_requests"))
                        .type_style(theme().typography.body_medium)
                        .color(theme().on_surface_variant),
                )
            } else {
                panel_list_sized(
                    "room-info:knock-list",
                    entries,
                    (repose_core::locals::get_window_container_height() * 0.8 - 64.0).max(160.0),
                )
            };
            ("knock_requests", knocks_body, no_button())
        }
        Panel::Notifications => ("notifications", Box(Modifier::new()), no_button()),
        Panel::Permissions => ("", Box(Modifier::new()), no_button()),
        Panel::PowerLevels => ("", Box(Modifier::new()), no_button()),
        Panel::Addresses => ("room_addresses", Box(Modifier::new()), no_button()),
        Panel::Invite => {
            let invite_value = input.get();
            match invite_space_members.take() {
                Some(Ok(list)) => {
                    *invite_space_members_list.borrow_mut() = (*list).clone();
                }
                Some(Err(_)) => {
                    *invite_space_loaded.borrow_mut() = false;
                    invite_space_ready.set(false);
                    let ready = invite_space_ready.clone();
                    repose_core::timer::scoped_delay_with_key(
                        format!("room-info:invite-space-retry:{room_id}"),
                        web_time::Duration::from_secs(2),
                        move || ready.set(true),
                    );
                }
                None => {}
            }
            if !*invite_space_loaded.borrow() && invite_space_ready.get() {
                *invite_space_loaded.borrow_mut() = true;
                let pool_room = room_id.clone();
                invite_space_members.start(&store, move |core| async move {
                    let parents = core
                        .room_parent_spaces(pool_room.clone())
                        .await
                        .unwrap_or_default();
                    if parents.is_empty() {
                        return Ok::<Vec<sages_core::DirectoryUser>, sages_core::FfiError>(
                            Vec::new(),
                        );
                    }
                    let room_members = core.list_members(pool_room).await.unwrap_or_default();
                    let excluded: std::collections::HashSet<String> =
                        room_members.iter().map(|m| m.user_id.clone()).collect();
                    let mut seen = std::collections::HashSet::new();
                    let mut found = Vec::new();
                    for space in &parents {
                        let members = core
                            .list_members(space.space_id.clone())
                            .await
                            .unwrap_or_default();
                        for member in members {
                            if member.membership != "join"
                                || member.is_me
                                || excluded.contains(&member.user_id)
                            {
                                continue;
                            }
                            if seen.insert(member.user_id.clone()) {
                                found.push(sages_core::DirectoryUser {
                                    user_id: member.user_id,
                                    display_name: member.display_name,
                                    avatar_url: member.avatar_url,
                                });
                            }
                        }
                    }
                    found.sort_by(|a, b| {
                        a.display_name
                            .clone()
                            .unwrap_or_else(|| a.user_id.clone())
                            .to_lowercase()
                            .cmp(
                                &b.display_name
                                    .clone()
                                    .unwrap_or_else(|| b.user_id.clone())
                                    .to_lowercase(),
                            )
                    });
                    Ok(found)
                });
            }
            let local_matches = member_suggestions(
                &invite_space_members_list.borrow(),
                &invite_value,
                MEMBER_SUGGESTION_LIMIT,
            );
            let directory_budget = MEMBER_SUGGESTION_LIMIT.saturating_sub(local_matches.len());
            let needle = invite_value
                .trim()
                .strip_prefix('@')
                .unwrap_or_else(|| invite_value.trim())
                .trim()
                .to_lowercase();
            if let Some(Ok(list)) = invite_suggestions.take() {
                *invite_suggestion_list.borrow_mut() = (*list).clone();
            }
            if invite_value != *invite_last_query.borrow() {
                *invite_last_query.borrow_mut() = invite_value.clone();
                if directory_budget > 0
                    && needle.encode_utf16().count() >= 2
                    && !needle.contains(':')
                {
                    let term = needle.clone();
                    let query = invite_value.clone();
                    invite_suggestions.start(&store, move |core| async move {
                        let found = core
                            .search_users(term, (directory_budget * 4) as u64)
                            .await?;
                        Ok(member_suggestions(&found, &query, directory_budget))
                    });
                } else {
                    invite_suggestion_list.borrow_mut().clear();
                }
            }
            let invite_valid = is_matrix_user_id(&invite_value);
            let room = room_id.clone();
            let user = invite_value.trim().to_owned();
            let send = {
                let st = store.clone();
                let act = action.clone();
                let act_content = action.clone();
                let (success, error) = (action_success.clone(), action_error.clone());
                let (room, user) = (room.clone(), user.clone());
                let invite_enabled = can_invite && invite_valid && !action.pending();
                Button(
                    Modifier::new(),
                    move || {
                        let (room, user) = (room.clone(), user.clone());
                        perform_msg(
                            &st,
                            &act,
                            &success,
                            &error,
                            Some("invitation_sent"),
                            Some("failed_to_send_invitation"),
                            move |core| async move {
                                core.invite_user(room, user).await?;
                                Ok(false)
                            },
                        );
                    },
                    ButtonConfig {
                        enabled: invite_enabled,
                        ..Default::default()
                    },
                    move || {
                        if act_content.pending() {
                            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child(
                                (
                                    LoadingIndicator(
                                        None,
                                        LoadingIndicatorConfig {
                                            modifier: Modifier::new().size(Dp(16.0), Dp(16.0)),
                                            ..Default::default()
                                        },
                                    ),
                                    Text(l10n::text("invite")),
                                ),
                            )
                        } else {
                            Text(l10n::text("invite"))
                        }
                    },
                )
            };
            let local_ids: std::collections::HashSet<String> =
                local_matches.iter().map(|m| m.user_id.clone()).collect();
            let directory_matches: Vec<sages_core::DirectoryUser> = invite_suggestion_list
                .borrow()
                .iter()
                .filter(|user| !local_ids.contains(&user.user_id))
                .cloned()
                .collect();
            let local_label = store
                .parent_spaces
                .get()
                .get(&room)
                .and_then(|parents| {
                    if parents.len() == 1 {
                        parents[0].name.clone()
                    } else {
                        None
                    }
                })
                .map(|name| l10n::text_with("space_members_of", &[&name]))
                .unwrap_or_else(|| l10n::text("space_members_of_any"));
            let mut body_children: Vec<View> = vec![
                Text(l10n::text(
                    "enter_the_matrix_id_of_the_user_you_want_to_invite",
                ))
                .type_style(theme().typography.body_medium),
                Box(Modifier::new().height(Dp(12.0))),
                OutlinedTextField(
                    Modifier::new().fill_max_width(),
                    invite_value.clone(),
                    {
                        let f = input.clone();
                        let err = invite_error.clone();
                        move |v| {
                            err.set(None);
                            f.set(v)
                        }
                    },
                    OutlinedTextFieldConfig {
                        label: Some(l10n::text("user_id")),
                        placeholder: Some(l10n::text("user_id_placeholder")),
                        single_line: true,
                        is_error: invite_error.get().is_some(),
                        supporting_text: invite_error.get(),
                        enabled: !action.pending(),
                        ..Default::default()
                    },
                ),
            ];
            let mut suggestion_rows: Vec<View> = Vec::new();
            let mut push_group = |label: String, group: Vec<sages_core::DirectoryUser>| {
                if group.is_empty() {
                    return;
                }
                suggestion_rows.push(
                    Text(label)
                        .type_style(theme().typography.label_medium)
                        .color(theme().primary)
                        .modifier(Modifier::new().padding(Dp(4.0))),
                );
                for user in group {
                    let picked = input.clone();
                    let user_id = user.user_id.clone();
                    let display = user
                        .display_name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| user.user_id.clone());
                    suggestion_rows.push(ListItem(
                        display.clone(),
                        Some(user.user_id.clone()),
                        None,
                        Some(crate::components::avatar::palette_avatar(
                            &store,
                            &display,
                            user.avatar_url.as_deref(),
                            Dp(28.0),
                            &user_id,
                        )),
                        None,
                        Some(Rc::new(move || picked.set(user_id.clone()))),
                        None,
                        ListItemConfig {
                            two_line_height: Dp(56.0),
                            horizontal_padding: Dp(16.0),
                            ..Default::default()
                        },
                    ));
                }
            };
            push_group(local_label, local_matches);
            push_group(l10n::text("people_on_your_server"), directory_matches);
            if !suggestion_rows.is_empty() {
                body_children.push(Box(Modifier::new().height(Dp(4.0))));
                body_children.extend(suggestion_rows);
            }
            (
                "invite_user",
                Column(Modifier::new().fill_max_width()).with_children(body_children),
                send,
            )
        }
        Panel::Report => ("report_room", Box(Modifier::new()), no_button()),
        Panel::Leave => {
            let leave_room = room_id.clone();
            let leave_enabled = !action.pending();
            let leave = {
                let st = store.clone();
                let act_click = action.clone();
                let act_content = action.clone();
                let (success, error) = (action_success.clone(), action_error.clone());
                let dlg = dialog.clone();
                let th = theme();
                Button(
                    Modifier::new(),
                    move || {
                        let room = leave_room.clone();
                        if perform_msg(
                            &st,
                            &act_click,
                            &success,
                            &error,
                            None,
                            Some("failed_to_leave_room"),
                            move |core| async move {
                                core.leave_room(room).await?;
                                Ok(true)
                            },
                        ) {
                            dlg.dismiss();
                        }
                    },
                    ButtonConfig {
                        enabled: leave_enabled,
                        colors: Some(ButtonColors {
                            container_color: th.error,
                            content_color: th.on_error,
                            disabled_container_color: th.error,
                            disabled_content_color: th.on_error,
                        }),
                        ..Default::default()
                    },
                    move || {
                        if act_content.pending() {
                            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child(
                                (
                                    LoadingIndicator(
                                        None,
                                        LoadingIndicatorConfig {
                                            modifier: Modifier::new().size(Dp(16.0), Dp(16.0)),
                                            ..Default::default()
                                        },
                                    ),
                                    Text(l10n::text("leave")),
                                ),
                            )
                        } else {
                            Text(l10n::text("leave"))
                        }
                    },
                )
            };
            (
                "leave_room",
                Text(l10n::text(
                    "you_will_no_longer_receive_messages_from_this_room_you_can_rejoin_if_invited_again",
                )),
                leave,
            )
        }
    };
    let my_level = store
        .active_user_id()
        .and_then(|user| snapshot.power_levels.users.get(&user).copied())
        .unwrap_or(snapshot.power_levels.users_default);
    let overlay = if is_permissions {
        permissions_sheet(
            &store,
            &room_id,
            &snapshot.power_levels,
            my_level,
            permissions_sheet_state.clone(),
            permissions_tab.clone(),
            &action,
            &action_success,
            &action_error,
        )
    } else if is_power_levels {
        power_levels_sheet(
            &store,
            &room_id,
            &snapshot.power_levels,
            my_level,
            power_levels_sheet_state.clone(),
            data.as_ref().map(|d| d.members.clone()).unwrap_or_default(),
            &action,
            &action_success,
            &action_error,
        )
    } else if is_report {
        report_sheet(
            &store,
            &room_id,
            report_sheet_state,
            &input,
            &report_category,
            &action,
            &action_success,
            &action_error,
        )
    } else if is_members {
        let th = theme();
        let count = data.as_ref().map(|d| d.members.len()).unwrap_or(0) as u64;
        let invite_select = select.clone();
        let header = Row(Modifier::new()
            .fill_max_width()
            .justify_content(JustifyContent::SPACE_BETWEEN)
            .align_items(AlignItems::CENTER)
            .padding_values(pad_hv(Dp(16.0), Dp(12.0))))
        .child((
            Text(l10n::text_count("members_count", count)).type_style(th.typography.title_medium),
            FilledTonalButton(
                Modifier::new(),
                move || invite_select(Panel::Invite, String::new()),
                ButtonConfig::default(),
                || {
                    Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                        Icon(Symbols::person_add).size(Sp(18.0)),
                        Text(l10n::text("invite")),
                    ))
                },
            ),
        ));
        ModalBottomSheet(
            members_sheet_state.clone(),
            Modifier::new(),
            Column(Modifier::new().fill_max_width().height(Dp(
                (repose_core::locals::get_window_container_height() * 0.8).max(0.0),
            )))
            .child((header, HorizontalDivider(Default::default()), body)),
            Default::default(),
        )
    } else if is_member {
        let content = Column(Modifier::new().fill_max_width()).child(body);
        ModalBottomSheet(
            member_sheet_state.clone(),
            Modifier::new(),
            crate::components::sheets::scroll_sheet_content(&member_sheet_state, content),
            Default::default(),
        )
    } else if is_knocks {
        let th = theme();
        let count = data.as_ref().map(|d| d.knocks.len()).unwrap_or(0) as u64;
        let header = Row(Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(Dp(16.0), Dp(12.0))))
        .child(
            Text(l10n::text_count("knock_requests_count", count))
                .type_style(th.typography.title_medium),
        );
        let decline_confirm = {
            let st = store.clone();
            let act = action.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            let dlg = decline_state.clone();
            let target = decline_target.clone();
            let reason = decline_reason.clone();
            let room = room_id.clone();
            Button(
                Modifier::new(),
                move || {
                    let Some((user, _)) = target.get().clone() else {
                        return;
                    };
                    let room = room.clone();
                    let text = reason.get().trim().to_owned();
                    let reason = (!text.is_empty()).then_some(text);
                    if perform_msg(
                        &st,
                        &act,
                        &success,
                        &error,
                        Some("knock_request_declined"),
                        Some("failed_to_decline_knock_request"),
                        move |core| async move {
                            core.decline_knock_request(room, user, reason).await?;
                            Ok(false)
                        },
                    ) {
                        target.set(None);
                        dlg.dismiss();
                    }
                },
                ButtonConfig {
                    colors: Some(ButtonColors {
                        container_color: th.error,
                        content_color: th.on_error,
                        disabled_container_color: th.error,
                        disabled_content_color: th.on_error,
                    }),
                    enabled: !action.pending(),
                    ..Default::default()
                },
                || Text(l10n::text("decline")),
            )
        };
        let decline_cancel = {
            let dlg = decline_state.clone();
            let target = decline_target.clone();
            TextButton(
                Modifier::new(),
                move || {
                    target.set(None);
                    dlg.dismiss();
                },
                ButtonConfig::default(),
                || Text(l10n::text("cancel")),
            )
        };
        let (decline_user, _) = decline_target.get().clone().unwrap_or_default();
        let decline_body = Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
            Text(l10n::text(
                "their_request_to_join_this_room_will_be_declined",
            )),
            OutlinedTextField(
                Modifier::new().fill_max_width(),
                decline_reason.get(),
                {
                    let f = decline_reason.clone();
                    move |v| f.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("reason_optional")),
                    single_line: true,
                    ..Default::default()
                },
            ),
        ));
        let decline_dialog = AlertDialog(
            decline_state.clone(),
            Text(l10n::text_with("decline_user_named", &[&decline_user])),
            decline_body,
            decline_confirm,
            Some(decline_cancel),
            AlertDialogConfig::default(),
        );
        let sheet = ModalBottomSheet(
            knocks_sheet_state.clone(),
            Modifier::new(),
            Column(Modifier::new().fill_max_width().height(Dp(
                (repose_core::locals::get_window_container_height() * 0.8).max(0.0),
            )))
            .child((header, HorizontalDivider(Default::default()), body)),
            Default::default(),
        );
        ZStack(Modifier::new().fill_max_size()).child((sheet, decline_dialog))
    } else if is_addresses {
        if addresses_reset.replace(false) {
            alt_edit.set(profile.alt_aliases.clone());
            new_alias.set(String::new());
        }
        let th = theme();
        let canonical = input.get();
        let aliases = alt_edit.get().clone();
        let alias_input = new_alias.get();
        let mut alias_rows: Vec<View> = Vec::new();
        for alias in aliases.iter() {
            let alt_edit = alt_edit.clone();
            let alias_value = alias.clone();
            alias_rows.push(ElevatedCard(
                CardConfig {
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
                move || {
                    Row(Modifier::new()
                        .fill_max_width()
                        .justify_content(JustifyContent::SPACE_BETWEEN)
                        .align_items(AlignItems::CENTER)
                        .padding(Dp(12.0)))
                    .child((
                        Text(alias_value.clone())
                            .type_style(theme().typography.body_medium)
                            .modifier(Modifier::new().weight(1.0)),
                        crate::components::core::icon_button(Symbols::delete, move || {
                            let mut next = alt_edit.get().clone();
                            next.retain(|candidate| candidate != &alias_value);
                            alt_edit.set(next);
                        }),
                    ))
                },
            ));
        }
        let save = {
            let st = store.clone();
            let act = action.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            let sheet = addresses_sheet_state.clone();
            let room = room_id.clone();
            let canonical = canonical.clone();
            let aliases = aliases.clone();
            Button(
                Modifier::new(),
                move || {
                    let room = room.clone();
                    let canonical = canonical.trim().to_owned();
                    let aliases = aliases.clone();
                    if perform_msg(
                        &st,
                        &act,
                        &success,
                        &error,
                        Some("room_aliases_updated"),
                        Some("failed_to_update_room_aliases"),
                        move |core| async move {
                            core.set_room_canonical_alias(
                                room,
                                (!canonical.is_empty()).then_some(canonical),
                                aliases,
                            )
                            .await?;
                            Ok(false)
                        },
                    ) {
                        sheet.dismiss();
                    }
                },
                ButtonConfig {
                    enabled: can_manage && !action.pending(),
                    ..Default::default()
                },
                || Text(l10n::text("save")),
            )
        };
        let cancel = {
            let sheet = addresses_sheet_state.clone();
            TextButton(
                Modifier::new(),
                move || sheet.dismiss(),
                ButtonConfig::default(),
                || Text(l10n::text("cancel")),
            )
        };
        let content = Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .padding_values(PaddingValues {
                    bottom: crate::theme::spacing::XXL,
                    ..PaddingValues::default()
                }),
        )
        .with_children(vec![
            Text(l10n::text("edit_room_addresses")).type_style(th.typography.title_large),
            Box(Modifier::new().height(Dp(16.0))),
            OutlinedTextField(
                Modifier::new().fill_max_width(),
                canonical.clone(),
                {
                    let f = input.clone();
                    move |v| f.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("primary_address_optional")),
                    placeholder: Some("#room:server.org".to_string()),
                    single_line: true,
                    ..Default::default()
                },
            ),
            Box(Modifier::new().height(Dp(12.0))),
            Text(l10n::text("alternative_addresses")).type_style(th.typography.title_small),
            Box(Modifier::new().height(Dp(8.0))),
            Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).child((
                OutlinedTextField(
                    Modifier::new().weight(1.0),
                    alias_input.clone(),
                    {
                        let f = new_alias.clone();
                        move |v| f.set(v)
                    },
                    OutlinedTextFieldConfig {
                        label: Some(l10n::text("add_alias")),
                        placeholder: Some("#alias:server.org".to_string()),
                        single_line: true,
                        ..Default::default()
                    },
                ),
                crate::components::core::icon_button(Symbols::add, {
                    let alt_edit = alt_edit.clone();
                    let new_alias = new_alias.clone();
                    let value = alias_input.clone();
                    move || {
                        if !value.trim().is_empty() {
                            let mut next = alt_edit.get().clone();
                            if !next.contains(&value) {
                                next.push(value.clone());
                                alt_edit.set(next);
                                new_alias.set(String::new());
                            }
                        }
                    }
                }),
            )),
            Box(Modifier::new().height(Dp(8.0))),
            Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(alias_rows),
            Box(Modifier::new().height(Dp(16.0))),
            Row(Modifier::new()
                .fill_max_width()
                .justify_content(JustifyContent::END)
                .gap(Dp(8.0)))
            .child((cancel, save)),
            Box(Modifier::new().height(Dp(12.0))),
        ]);
        ModalBottomSheet(
            addresses_sheet_state.clone(),
            Modifier::new(),
            crate::components::sheets::scroll_sheet_content(&addresses_sheet_state, content),
            Default::default(),
        )
    } else if is_notifications {
        let mode = data.as_ref().and_then(|d| d.mode.as_ref());
        notifications_sheet(
            &store,
            &room_id,
            notifications_sheet_state.clone(),
            mode,
            details.pending(),
            &action,
            &action_success,
            &action_error,
        )
    } else {
        form_with_icon(dialog, l10n::text(title), body, confirm, panel_icon)
    };
    let join_rule_picker =
        if pending_join_rule.get().is_some() || join_rule_picker_state.is_visible() {
            let rule = pending_join_rule
                .get()
                .clone()
                .unwrap_or(RoomJoinRule::Restricted);
            let st = store.clone();
            let act = action.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            let room = room_id.clone();
            let picker_state = join_rule_picker_state.clone();
            let pending = pending_join_rule.clone();
            join_rule_space_picker_sheet(
                join_rule_picker_state.clone(),
                rule.clone(),
                store.spaces.get(),
                picked_spaces.clone(),
                Rc::new(move |ids| {
                    let room = room.clone();
                    let rule = rule.clone();
                    if perform_msg(
                        &st,
                        &act,
                        &success,
                        &error,
                        Some("join_rule_updated"),
                        Some("failed_to_update_join_rule"),
                        move |core| async move {
                            core.set_room_join_rule(room, rule, ids).await?;
                            Ok(false)
                        },
                    ) {
                        pending.set(None);
                        picker_state.dismiss();
                    }
                }),
                Rc::new({
                    let pending = pending_join_rule.clone();
                    move || pending.set(None)
                }),
            )
        } else {
            Box(Modifier::new())
        };
    stacked(
        stacked(stacked(frame, overlay), join_rule_picker),
        crate::components::avatar::avatar_viewer_overlay(store.clone()),
    )
}

#[cfg(not(target_family = "wasm"))]
type Job = std::pin::Pin<Box<dyn Future<Output = Result<bool, FfiError>> + Send>>;
#[cfg(target_family = "wasm")]
type Job = std::pin::Pin<Box<dyn Future<Output = Result<bool, FfiError>>>>;

#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
fn perform_msg<F, Fut>(
    store: &Store,
    request: &Request<bool>,
    success: &Signal<Option<&'static str>>,
    error: &Signal<Option<&'static str>>,
    success_key: Option<&'static str>,
    error_key: Option<&'static str>,
    work: F,
) -> bool
where
    F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<bool, FfiError>> + Send + 'static,
{
    if request.pending() {
        return false;
    }
    success.set(success_key);
    error.set(error_key);
    request.start(store, work);
    true
}

#[cfg(not(target_family = "wasm"))]
fn perform<F, Fut>(store: &Store, request: &Request<bool>, work: F) -> bool
where
    F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<bool, FfiError>> + Send + 'static,
{
    if request.pending() {
        return false;
    }
    request.start(store, work);
    true
}

#[cfg(target_family = "wasm")]
#[allow(clippy::too_many_arguments)]
fn perform_msg<F, Fut>(
    store: &Store,
    request: &Request<bool>,
    success: &Signal<Option<&'static str>>,
    error: &Signal<Option<&'static str>>,
    success_key: Option<&'static str>,
    error_key: Option<&'static str>,
    work: F,
) -> bool
where
    F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<bool, FfiError>> + 'static,
{
    if request.pending() {
        return false;
    }
    success.set(success_key);
    error.set(error_key);
    request.start(store, work);
    true
}

#[cfg(target_family = "wasm")]
fn perform<F, Fut>(store: &Store, request: &Request<bool>, work: F) -> bool
where
    F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<bool, FfiError>> + 'static,
{
    if request.pending() {
        return false;
    }
    request.start(store, work);
    true
}

fn load_details(store: &Store, request: &Request<RoomDetails>, room: String, can_invite: bool) {
    request.start(store, move |core| async move {
        let (members, banned_members, mode, links, directory_visibility) = tokio::join!(
            core.list_members(room.clone()),
            core.list_banned_members(room.clone()),
            core.room_notification_mode(room.clone()),
            core.room_upgrade_links(room.clone()),
            core.room_directory_visibility(room.clone()),
        );
        let knocks = if can_invite {
            core.list_knock_requests(room).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(RoomDetails {
            members: members?,
            banned_members: banned_members.unwrap_or_default(),
            knocks,
            mode: mode.ok().flatten(),
            links,
            directory_visibility: directory_visibility.ok(),
        })
    });
}

fn settings_list_colors() -> ListItemColors {
    ListItemColors {
        container_color: theme().surface_container_low,
        ..Default::default()
    }
}

fn settings_row_config() -> ListItemConfig {
    ListItemConfig {
        colors: settings_list_colors(),
        one_line_height: Dp(48.0),
        two_line_height: Dp(64.0),
        horizontal_padding: Dp(12.0),
        trailing_padding: Dp(12.0),
        ..Default::default()
    }
}

fn group(items: Vec<View>) -> View {
    let mut separated = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            separated.push(HorizontalDivider(DividerConfig {
                color: theme().outline_variant,
                thickness: Dp(1.0),
                modifier: Modifier::new().padding_values(PaddingValues {
                    left: Dp(12.0),
                    right: Dp(12.0),
                    ..PaddingValues::default()
                }),
            }));
        }
        separated.push(item);
    }
    Box(Modifier::new()
        .fill_max_width()
        .padding_values(crate::components::core::pad_hv(Dp(12.0), Dp(4.0))))
    .child(ElevatedCard(
        CardConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
        || {
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        top: Dp(4.0),
                        bottom: Dp(4.0),
                        ..PaddingValues::default()
                    }),
            )
            .with_children(separated)
        },
    ))
}

fn room_section(key: &str) -> View {
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            left: Dp(16.0),
            top: Dp(12.0),
            bottom: Dp(4.0),
            ..PaddingValues::default()
        }))
    .child(
        Text(l10n::text(key))
            .type_style(theme().typography.title_small)
            .color(theme().primary),
    )
}

fn setting_icon(icon: Symbol) -> View {
    Icon(icon).size(Sp(24.0)).color(theme().on_surface_variant)
}

fn setting_content(
    leading: View,
    title: String,
    subtitle: Option<View>,
    trailing: Option<View>,
) -> View {
    let mut labels = vec![Text(title).type_style(theme().typography.body_large)];
    labels.extend(subtitle);
    let mut children = vec![
        leading,
        Space(Modifier::new().width(Dp(12.0))),
        Column(Modifier::new().weight(1.0)).with_children(labels),
    ];
    children.extend(trailing);
    Row(Modifier::new()
        .fill_max_width()
        .padding(Dp(12.0))
        .align_items(AlignItems::CENTER))
    .with_children(children)
}

fn setting_surface(content: View, enabled: bool, click: impl Fn() + 'static) -> View {
    ClickableSurface(
        click,
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            shape_radius: theme().shapes.medium,
            enabled,
            ..Default::default()
        },
        || content,
    )
}

fn setting_subtitle(text: String) -> View {
    Text(text)
        .type_style(theme().typography.body_small)
        .color(theme().on_surface_variant)
}

fn settings_action(
    key: &str,
    detail: Option<String>,
    icon: Symbol,
    action: Option<&str>,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    let content = setting_content(
        setting_icon(icon),
        l10n::text(key),
        detail.map(|text| setting_subtitle(text).max_lines(2).overflow_ellipsize()),
        action.map(|key| {
            Text(l10n::text(key))
                .type_style(theme().typography.label_large)
                .color(theme().primary)
        }),
    );
    setting_surface(content, enabled, click)
}

fn nav_row(key: &str, detail: Option<String>, icon: Symbol, click: impl Fn() + 'static) -> View {
    let content = setting_content(
        setting_icon(icon),
        l10n::text(key),
        detail.map(|text| setting_subtitle(text).max_lines(2).overflow_ellipsize()),
        Some(setting_icon(Symbols::keyboard_arrow_right)),
    );
    setting_surface(content, true, click)
}

const MEMBER_SUGGESTION_LIMIT: usize = 5;

fn member_suggestions(
    members: &[sages_core::DirectoryUser],
    query: &str,
    limit: usize,
) -> Vec<sages_core::DirectoryUser> {
    let trimmed = query.trim();
    let needle = trimmed
        .strip_prefix('@')
        .unwrap_or(trimmed)
        .trim()
        .to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    members
        .iter()
        .filter(|member| !member.user_id.eq_ignore_ascii_case(trimmed))
        .filter(|member| {
            member.user_id.to_lowercase().contains(&needle)
                || member
                    .display_name
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
        })
        .take(limit)
        .cloned()
        .collect()
}

fn is_matrix_user_id(value: &str) -> bool {
    let id = value.trim();
    if id.chars().count() < 4 || !id.starts_with('@') || id.chars().any(char::is_whitespace) {
        return false;
    }
    match id.find(':') {
        Some(colon) => colon > 1 && colon < id.len() - 1,
        None => false,
    }
}

fn join_rule_subtitle(rule: &RoomJoinRule, count: usize) -> String {
    if matches!(
        rule,
        RoomJoinRule::Restricted | RoomJoinRule::KnockRestricted
    ) {
        let word = if count == 1 { "space" } else { "spaces" };
        l10n::text_with(
            "join_rule_n_spaces_allowed",
            &[&join_rule_room_display(rule), &count.to_string(), word],
        )
    } else {
        join_rule_room_display(rule)
    }
}

fn join_rule_display(rule: &RoomJoinRule) -> String {
    let key = match rule {
        RoomJoinRule::Public => "public_anyone_can_join",
        RoomJoinRule::Invite => "invite_only",
        RoomJoinRule::Knock => "knock_ask_to_join",
        RoomJoinRule::Restricted => "space_members_can_join",
        RoomJoinRule::KnockRestricted => "ask_to_join_with_space_members",
    };
    l10n::text(key)
}

fn join_rule_room_display(rule: &RoomJoinRule) -> String {
    let key = match rule {
        RoomJoinRule::Public => "public",
        RoomJoinRule::Invite => "invite_only",
        RoomJoinRule::Knock => "knock",
        RoomJoinRule::Restricted => "restricted",
        RoomJoinRule::KnockRestricted => "knock_restricted",
    };
    l10n::text(key)
}

fn history_visibility_room_display(visibility: &RoomHistoryVisibility) -> String {
    let key = match visibility {
        RoomHistoryVisibility::WorldReadable => "visible_to_anyone",
        RoomHistoryVisibility::Shared => "visible_to_all_members",
        RoomHistoryVisibility::Joined => "since_joined",
        RoomHistoryVisibility::Invited => "since_invited",
    };
    l10n::text(key)
}

fn history_visibility_display(visibility: &RoomHistoryVisibility) -> String {
    let key = match visibility {
        RoomHistoryVisibility::WorldReadable => "anyone",
        RoomHistoryVisibility::Shared => "all_members",
        RoomHistoryVisibility::Joined => "since_joined",
        RoomHistoryVisibility::Invited => "since_invited",
    };
    l10n::text(key)
}

fn dropdown_row(
    key: &str,
    icon: Symbol,
    current: String,
    options: Vec<(String, bool)>,
    enabled: bool,
    on_select: Rc<dyn Fn(usize)>,
) -> View {
    let state = remember_with_key(format!("room-info:dropdown:{key}"), MenuState::new);
    let expanded = remember_with_key(format!("room-info:dropdown-expanded:{key}"), || {
        signal(false)
    });
    let is_expanded = expanded.get() && enabled;
    let mut entries = Vec::new();
    for (index, (label, selected)) in options.iter().enumerate() {
        let select = on_select.clone();
        let expanded = expanded.clone();
        let mut item = DropdownMenuItem::new(label.clone(), move || {
            expanded.set(false);
            select(index);
        });
        if *selected {
            item = item.leading_icon(Icon(Symbols::check).size(Sp(24.0)));
        }
        entries.push(DropdownMenuEntry::Item(item));
    }
    let open = expanded.clone();
    let trigger = ClickableSurface(
        move || open.set(true),
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width().focusable(false),
            shape_radius: theme().shapes.medium,
            enabled,
            ..Default::default()
        },
        || {
            setting_content(
                setting_icon(icon),
                l10n::text(key),
                Some(setting_subtitle(current)),
                Some(setting_icon(Symbols::arrow_drop_down)),
            )
        },
    );
    ExposedDropdownMenuBox(
        is_expanded,
        {
            let expanded = expanded.clone();
            move |open| expanded.set(enabled && open)
        },
        trigger,
        state,
        Modifier::new().fill_max_width(),
        Modifier::new(),
        entries,
        DropdownMenuConfig::default(),
    )
}

fn role_badge(level: i64) -> (String, repose_core::Color) {
    let th = theme();
    if level >= 150 {
        (l10n::text("owner"), th.secondary)
    } else if level >= 100 {
        (l10n::text("admin"), th.primary)
    } else if level >= 50 {
        (l10n::text("mod"), th.tertiary)
    } else if level > 0 {
        (l10n::text("custom"), th.secondary)
    } else {
        (l10n::text("user"), th.on_surface_variant)
    }
}

fn empty_power_level_changes() -> RoomPowerLevelChanges {
    RoomPowerLevelChanges {
        users_default: None,
        events_default: None,
        state_default: None,
        ban: None,
        kick: None,
        redact: None,
        invite: None,
        room_name: None,
        room_avatar: None,
        room_topic: None,
        space_child: None,
        beacon: None,
        beacon_info: None,
    }
}

fn apply_permission_change(
    store: &Rc<Store>,
    room_id: &str,
    action: &Rc<Request<bool>>,
    success: &Rc<Signal<Option<&'static str>>>,
    error: &Rc<Signal<Option<&'static str>>>,
    key: &str,
    value: i64,
) {
    let mut changes = empty_power_level_changes();
    match key {
        "ban_users" => changes.ban = Some(value),
        "kick_users" => changes.kick = Some(value),
        "invite_users" => changes.invite = Some(value),
        "redact_messages_others" => changes.redact = Some(value),
        "send_messages_default" => changes.events_default = Some(value),
        "change_room_name" => changes.room_name = Some(value),
        "change_room_avatar" => changes.room_avatar = Some(value),
        "change_topic" => changes.room_topic = Some(value),
        "default_user_level" => changes.users_default = Some(value),
        "default_state_event_level" => changes.state_default = Some(value),
        "manage_space_children" => changes.space_child = Some(value),
        "share_live_location" => changes.beacon = Some(value),
        "manage_live_location" => changes.beacon_info = Some(value),
        _ => return,
    }
    let (st, room, request) = (store.clone(), room_id.to_owned(), action.clone());
    let (success, error) = (success.clone(), error.clone());
    perform_msg(
        &st,
        &request,
        &success,
        &error,
        Some("permissions_updated"),
        Some("failed_to_update_permissions"),
        move |core| {
            let (room, changes) = (room.clone(), changes.clone());
            Box::pin(async move {
                core.apply_power_level_changes(room, changes).await?;
                Ok(false)
            })
        },
    );
}

fn permission_slider_row(
    key: &'static str,
    icon: Symbol,
    value: i64,
    can_edit: bool,
    on_commit: Rc<dyn Fn(i64)>,
) -> View {
    let live = remember_with_key(format!("room-info:perm:{key}:{value}"), || {
        signal(value as f32)
    });
    let current = live.get();
    let level = current.round() as i64;
    let (badge_text, badge_color) = role_badge(level);
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            color: theme().surface_container_low,
            shape_radius: Dp(12.0),
            ..Default::default()
        },
        move || {
            let badge = Surface(
                SurfaceConfig {
                    color: badge_color.with_alpha_f32(0.1),
                    shape_radius: Dp(4.0),
                    ..Default::default()
                },
                move || {
                    Text(l10n::text_with(
                        "role_chip",
                        &[&badge_text, &level.to_string()],
                    ))
                    .type_style(theme().typography.label_small)
                    .color(badge_color)
                    .modifier(Modifier::new().padding_values(pad_hv(Dp(8.0), Dp(4.0))))
                },
            );
            let slider = if can_edit {
                let commit = on_commit.clone();
                Slider(
                    current,
                    (0.0, 100.0),
                    Some(1.0),
                    {
                        let live = live.clone();
                        move |value| live.set(value)
                    },
                    SliderConfig {
                        on_value_change_finished: Some({
                            let live = live.clone();
                            Rc::new(move || commit(live.get().round() as i64))
                        }),
                        ..Default::default()
                    },
                )
            } else {
                Text(l10n::text("you_don_t_have_permission_to_change_this"))
                    .type_style(theme().typography.body_small)
                    .color(theme().on_surface_variant)
            };
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(12.0))
                    .gap(Dp(8.0)),
            )
            .child((
                Row(Modifier::new()
                    .fill_max_width()
                    .gap(Dp(8.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    Icon(icon).size(Sp(24.0)).color(theme().primary),
                    Text(l10n::text(key))
                        .type_style(theme().typography.body_medium)
                        .modifier(Modifier::new().weight(1.0)),
                    badge,
                )),
                slider,
            ))
        },
    )
}

fn pl_role(level: i64) -> (Symbol, repose_core::Color, String) {
    let th = theme();
    if level >= 150 {
        (
            Symbols::admin_panel_settings,
            th.secondary,
            l10n::text("owner"),
        )
    } else if level >= 100 {
        (
            Symbols::admin_panel_settings,
            th.primary,
            l10n::text("admin"),
        )
    } else if level >= 50 {
        (Symbols::shield, th.tertiary, l10n::text("moderator"))
    } else {
        (Symbols::person, th.on_surface_variant, l10n::text("user"))
    }
}

fn power_levels_sheet(
    store: &Rc<Store>,
    room_id: &str,
    levels: &RoomPowerLevels,
    my_level: i64,
    sheet: Rc<SheetState>,
    members: Vec<MemberSummary>,
    action: &Rc<Request<bool>>,
    success: &Rc<Signal<Option<&'static str>>>,
    error: &Rc<Signal<Option<&'static str>>>,
) -> View {
    let th = theme();
    let selected = remember_with_key(format!("room-info:pl-selected:{room_id}"), || {
        signal(None::<(String, String, i64)>)
    });
    let stage = remember_with_key(format!("room-info:pl-stage:{room_id}"), || {
        signal(None::<&'static str>)
    });
    let role_dialog = remember_with_key(
        format!("room-info:pl-role-dialog:{room_id}"),
        DialogState::new,
    );
    let custom_dialog = remember_with_key(
        format!("room-info:pl-custom-dialog:{room_id}"),
        DialogState::new,
    );
    let stage_value = stage.get();
    if (stage_value == Some("role")) != role_dialog.is_visible() {
        if stage_value == Some("role") {
            role_dialog.show();
        } else {
            role_dialog.dismiss();
        }
    }
    if (stage_value == Some("custom")) != custom_dialog.is_visible() {
        if stage_value == Some("custom") {
            custom_dialog.show();
        } else {
            custom_dialog.dismiss();
        }
    }

    let update = {
        let (store, room, action, success, error) = (
            store.clone(),
            room_id.to_owned(),
            action.clone(),
            success.clone(),
            error.clone(),
        );
        Rc::new(move |user_id: String, level: i64| {
            let room = room.clone();
            perform_msg(
                &store,
                &action,
                &success,
                &error,
                Some("power_level_updated"),
                Some("failed_to_update_power_level"),
                move |core| async move {
                    core.update_power_level_for_user(room, user_id, level)
                        .await?;
                    Ok(false)
                },
            );
        }) as Rc<dyn Fn(String, i64)>
    };

    let mut cards: Vec<View> = Vec::new();
    for member in &members {
        let level = levels
            .users
            .get(&member.user_id)
            .copied()
            .unwrap_or(levels.users_default);
        let can_edit = my_level > level && my_level >= 100;
        let (icon, color, role_label) = pl_role(level);
        let name = member
            .display_name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| member.user_id.clone());
        let pick = selected.clone();
        let pick_stage = stage.clone();
        let pick_user = member.user_id.clone();
        let pick_name = name.clone();
        let row = Row(Modifier::new()
            .fill_max_width()
            .padding(Dp(12.0))
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER)
            .indication(repose_material::ripple::ripple(
                repose_material::ripple::RippleConfig::default(),
            ))
            .clickable()
            .on_click(move || {
                if can_edit {
                    pick.set(Some((pick_user.clone(), pick_name.clone(), level)));
                    pick_stage.set(Some("role"));
                }
            }))
        .child((
            Row(Modifier::new()
                .weight(1.0)
                .gap(Dp(8.0))
                .align_items(AlignItems::CENTER))
            .child((
                Icon(icon).size(Sp(24.0)).color(color),
                Column(Modifier::new().weight(1.0)).child((
                    Text(name.clone())
                        .type_style(th.typography.body_medium)
                        .max_lines(1)
                        .overflow_ellipsize(),
                    Text(role_label)
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize(),
                )),
            )),
            if can_edit {
                Text(l10n::text("tap_to_edit"))
                    .type_style(th.typography.label_small)
                    .color(th.primary)
            } else {
                Box(Modifier::new())
            },
        ));
        let row = row;
        cards.push(ElevatedCard(
            CardConfig {
                modifier: Modifier::new().fill_max_width(),
                enabled: can_edit,
                ..Default::default()
            },
            move || row,
        ));
    }

    let dismiss_sheet = sheet.clone();
    let content = ScrollArea(
        Modifier::new().fill_max_width(),
        remember_scroll_state(format!("room-info:power-levels-scroll:{room_id}")),
        Column(Modifier::new().fill_max_width().padding(Dp(16.0))).with_children(vec![
            Text(l10n::text("manage_permissions")).type_style(th.typography.title_large),
            Box(Modifier::new().height(Dp(12.0))),
            Surface(
                SurfaceConfig {
                    color: th.surface_variant,
                    shape_radius: th.shapes.medium,
                    ..Default::default()
                },
                move || {
                    Column(Modifier::new().padding(Dp(12.0))).child((
                        Text(l10n::text("default_permissions"))
                            .type_style(th.typography.title_small),
                        Box(Modifier::new().height(Dp(8.0))),
                        Text(l10n::text_with(
                            "power_levels_summary",
                            &[
                                &levels.ban.to_string(),
                                &levels.kick.to_string(),
                                &levels.redact.to_string(),
                                &levels.invite.to_string(),
                            ],
                        ))
                        .type_style(th.typography.body_small),
                    ))
                },
            ),
            Box(Modifier::new().height(Dp(16.0))),
            Text(l10n::text("members_room")).type_style(th.typography.title_small),
            Box(Modifier::new().height(Dp(8.0))),
            Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(cards),
            Box(Modifier::new().height(Dp(16.0))),
            Button(
                Modifier::new().fill_max_width(),
                move || dismiss_sheet.dismiss(),
                ButtonConfig::default(),
                || Text(l10n::text("close")),
            ),
            Box(Modifier::new().height(Dp(12.0))),
        ]),
    );
    let sheet_view = ModalBottomSheet(sheet, Modifier::new(), content, Default::default());

    let role_option = |label: String, is_selected: bool, on_click: Rc<dyn Fn()>| {
        ListItem(
            label,
            None,
            None,
            if is_selected {
                Some(
                    Icon(Symbols::admin_panel_settings)
                        .size(Sp(24.0))
                        .color(th.primary)
                        .semantics(Semantics::new(Role::Image).with_label(l10n::text("selected"))),
                )
            } else {
                None
            },
            None,
            Some(on_click),
            None,
            settings_row_config(),
        )
    };

    let role_view = if let Some((user_id, name, level)) = selected.get() {
        let close = stage.clone();
        let update_role = update.clone();
        let pick_user = user_id.clone();
        let pick_stage = stage.clone();
        let options: Vec<View> = vec![
            ("admin_100", (100..150).contains(&level), 100),
            ("moderator_50", (50..100).contains(&level), 50),
            ("owner", level >= 150 && level < i32::MAX as i64, 150),
            ("user_0", level < 50, 0),
        ]
        .into_iter()
        .map(|(label, is_selected, value)| {
            let update_role = update_role.clone();
            let pick_user = pick_user.clone();
            let close = close.clone();
            role_option(
                l10n::text(label),
                is_selected,
                Rc::new(move || {
                    update_role(pick_user.clone(), value);
                    close.set(None);
                }),
            )
        })
        .collect();
        let custom_selected = level < i32::MAX as i64 && ![0, 50, 100, 150].contains(&level);
        let mut all_options = options;
        all_options.push(role_option(
            l10n::text("custom"),
            custom_selected,
            Rc::new(move || pick_stage.set(Some("custom"))),
        ));
        let dismiss = stage.clone();
        AlertDialog(
            role_dialog.clone(),
            Text(l10n::text_with("change_role_for", &[&name])),
            Column(Modifier::new().fill_max_width()).with_children(all_options),
            Box(Modifier::new()),
            Some(TextButton(
                Modifier::new(),
                move || dismiss.set(None),
                ButtonConfig::default(),
                || Text(l10n::text("cancel")),
            )),
            AlertDialogConfig {
                properties: DialogProperties {
                    on_dismiss_request: Some(Rc::new({
                        let stage = stage.clone();
                        move || stage.set(None)
                    })),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    } else {
        Box(Modifier::new())
    };

    let custom_view = if stage_value == Some("custom") {
        if let Some((user_id, name, level)) = selected.get() {
            let custom_level = remember_with_key(
                format!("room-info:pl-custom:{room_id}:{user_id}:{level}"),
                || signal(level.clamp(0, 100) as f32),
            );
            let current = custom_level.get();
            let current_int = current.round() as i64;
            let (_, _, role_label) = pl_role(current_int);
            let set_live = custom_level.clone();
            let apply_user = user_id.clone();
            let apply_update = update.clone();
            let apply_close = stage.clone();
            let cancel_close = stage.clone();
            AlertDialog(
                custom_dialog.clone(),
                Text(l10n::text("set_custom_power_level")),
                Column(Modifier::new().fill_max_width().gap(Dp(8.0))).child((
                    Text(l10n::text_with("custom_power_level_for", &[&name]))
                        .type_style(th.typography.body_medium),
                    Text(l10n::text_with(
                        "current_power_level",
                        &[&current_int.to_string()],
                    ))
                    .type_style(th.typography.body_large)
                    .color(th.primary),
                    Slider(
                        current,
                        (0.0, 100.0),
                        Some(1.0),
                        move |value| set_live.set(value),
                        SliderConfig::default(),
                    ),
                    Text(l10n::text_with(
                        "level_with_label",
                        &[&current_int.to_string(), &role_label],
                    ))
                    .type_style(th.typography.body_small)
                    .color(th.on_surface_variant),
                )),
                Button(
                    Modifier::new(),
                    move || {
                        apply_update(apply_user.clone(), current_int);
                        apply_close.set(None);
                    },
                    ButtonConfig::default(),
                    || Text(l10n::text("set")),
                ),
                Some(TextButton(
                    Modifier::new(),
                    move || cancel_close.set(None),
                    ButtonConfig::default(),
                    || Text(l10n::text("cancel")),
                )),
                AlertDialogConfig {
                    properties: DialogProperties {
                        on_dismiss_request: Some(Rc::new({
                            let stage = stage.clone();
                            move || stage.set(None)
                        })),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
        } else {
            Box(Modifier::new())
        }
    } else {
        Box(Modifier::new())
    };

    ZStack(Modifier::new().fill_max_width()).child((sheet_view, role_view, custom_view))
}

fn permissions_sheet(
    store: &Rc<Store>,
    room_id: &str,
    levels: &RoomPowerLevels,
    my_level: i64,
    sheet: Rc<SheetState>,
    tab: Rc<Signal<usize>>,
    action: &Rc<Request<bool>>,
    success: &Rc<Signal<Option<&'static str>>>,
    error: &Rc<Signal<Option<&'static str>>>,
) -> View {
    let can_edit = my_level >= levels.state_default;
    let tabs = ["general", "messages", "room_settings", "advanced"];
    let selected = tab.get().min(tabs.len() - 1);
    let rows: Vec<(&'static str, Symbol, i64)> = match selected {
        0 => vec![
            ("ban_users", Symbols::block, levels.ban),
            ("kick_users", Symbols::exit_to_app, levels.kick),
            ("invite_users", Symbols::person_add, levels.invite),
            ("redact_messages_others", Symbols::delete, levels.redact),
        ],
        1 => vec![(
            "send_messages_default",
            Symbols::chat_bubble,
            levels.events_default,
        )],
        2 => vec![
            ("change_room_name", Symbols::edit, levels.room_name),
            ("change_room_avatar", Symbols::image, levels.room_avatar),
            ("change_topic", Symbols::subject, levels.room_topic),
        ],
        _ => vec![
            ("default_user_level", Symbols::person, levels.users_default),
            (
                "default_state_event_level",
                Symbols::settings,
                levels.state_default,
            ),
            (
                "manage_space_children",
                Symbols::account_tree,
                levels.space_child,
            ),
            (
                "share_live_location",
                Symbols::location_searching,
                levels.beacon,
            ),
            (
                "manage_live_location",
                Symbols::location_searching,
                levels.beacon_info,
            ),
        ],
    };
    let mut sliders = Vec::new();
    for (key, icon, value) in rows {
        let (st, room, request) = (store.clone(), room_id.to_owned(), action.clone());
        let (success, error) = (success.clone(), error.clone());
        let commit_key = key;
        sliders.push(permission_slider_row(
            key,
            icon,
            value,
            can_edit,
            Rc::new(move |value| {
                apply_permission_change(&st, &room, &request, &success, &error, commit_key, value);
            }),
        ));
    }
    let tab_views: Vec<Tab> = tabs
        .iter()
        .enumerate()
        .map(|(index, label)| Tab {
            label: l10n::text(label),
            icon: None,
            label_view: None,
            on_click: {
                let tab = tab.clone();
                Rc::new(move || tab.set(index))
            },
            enabled: true,
            interaction_source: None,
        })
        .collect();
    let content = ScrollArea(
        Modifier::new().fill_max_width(),
        remember_scroll_state(format!("room-info:permissions-scroll:{room_id}")),
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .gap(Dp(12.0)),
        )
        .child((
            Text(l10n::text("room_permissions"))
                .type_style(theme().typography.title_large)
                .font_weight(FontWeight::SEMI_BOLD)
                .font_family(crate::theme::FONT_GOOGLE_SANS_FLEX),
            TabRow(selected, tab_views, TabRowConfig::default()),
            Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(sliders),
            Button(
                Modifier::new().fill_max_width(),
                {
                    let sheet = sheet.clone();
                    move || sheet.dismiss()
                },
                ButtonConfig::default(),
                || Text(l10n::text("done")),
            ),
        )),
    );
    ModalBottomSheet(sheet, Modifier::new(), content, Default::default())
}

pub(crate) fn join_rule_space_picker_sheet(
    sheet: Rc<SheetState>,
    rule: RoomJoinRule,
    spaces: Vec<sages_core::SpaceInfo>,
    selected: Rc<Signal<Vec<String>>>,
    on_save: Rc<dyn Fn(Vec<String>)>,
    on_cancel: Rc<dyn Fn()>,
) -> View {
    let th = theme();
    let asks = rule == RoomJoinRule::KnockRestricted;
    let selected_ids = selected.get().clone();
    let mut rows: Vec<View> = Vec::new();
    for space in spaces.iter() {
        let is_selected = selected_ids.contains(&space.room_id);
        let toggle = selected.clone();
        let room_id = space.room_id.clone();
        rows.push(Surface(
            SurfaceConfig {
                color: if is_selected {
                    th.secondary_container
                } else {
                    th.surface_container_low
                },
                shape_radius: th.shapes.medium,
                modifier: Modifier::new()
                    .fill_max_width()
                    .clickable()
                    .on_click(move || {
                        let mut next = toggle.get().clone();
                        if next.contains(&room_id) {
                            next.retain(|id| id != &room_id);
                        } else {
                            next.push(room_id.clone());
                        }
                        toggle.set(next);
                    }),
                ..Default::default()
            },
            {
                let space = space.clone();
                move || {
                    let th = theme();
                    Row(Modifier::new()
                        .fill_max_width()
                        .align_items(AlignItems::CENTER)
                        .padding(Dp(12.0)))
                    .child((
                        Icon(Symbols::workspaces).size(Sp(24.0)).color(th.primary),
                        Box(Modifier::new().width(Dp(12.0))),
                        Column(Modifier::new().weight(1.0)).child((
                            Text(space.name.clone()).type_style(th.typography.body_large),
                            Text(space.topic.clone().unwrap_or_else(|| space.room_id.clone()))
                                .type_style(th.typography.body_small)
                                .color(th.on_surface_variant)
                                .max_lines(2)
                                .overflow_ellipsize(),
                        )),
                        if is_selected {
                            Icon(Symbols::check).size(Sp(24.0)).color(th.primary)
                        } else {
                            Box(Modifier::new())
                        },
                    ))
                }
            },
        ));
    }
    let list = if spaces.is_empty() {
        Text(l10n::text(
            "no_spaces_available_join_or_create_a_space_first_then_set_this_access_level",
        ))
        .type_style(th.typography.body_medium)
        .color(th.error)
    } else {
        panel_list_sized("join-rule:space-list", rows, 300.0)
    };
    let save_enabled = !spaces.is_empty() && !selected_ids.is_empty();
    let cancel = {
        let sheet = sheet.clone();
        let on_cancel = on_cancel.clone();
        TextButton(
            Modifier::new(),
            move || {
                on_cancel();
                sheet.dismiss();
            },
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )
    };
    let save = {
        let selected = selected.clone();
        let on_save = on_save.clone();
        Button(
            Modifier::new(),
            move || on_save(selected.get().clone()),
            ButtonConfig {
                enabled: save_enabled,
                ..Default::default()
            },
            || Text(l10n::text("save")),
        )
    };
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .padding_values(PaddingValues {
                bottom: crate::theme::spacing::XXL,
                ..PaddingValues::default()
            }),
    )
    .with_children(vec![
        Text(l10n::text(if asks {
            "ask_to_join_with_space_members"
        } else {
            "space_members_can_join"
        }))
        .type_style(th.typography.title_large),
        Box(Modifier::new().height(Dp(8.0))),
        Text(l10n::text(if asks {
            "members_of_the_selected_spaces_can_ask_to_join_a_room_admin_approves_each_request"
        } else {
            "members_of_the_selected_spaces_can_join_without_an_invite"
        }))
        .type_style(th.typography.body_medium)
        .color(th.on_surface_variant),
        Box(Modifier::new().height(Dp(16.0))),
        list,
        Box(Modifier::new().height(Dp(16.0))),
        Row(Modifier::new()
            .fill_max_width()
            .justify_content(JustifyContent::END)
            .gap(Dp(8.0)))
        .child((cancel, save)),
    ]);
    ModalBottomSheet(
        sheet.clone(),
        Modifier::new(),
        crate::components::sheets::scroll_sheet_content(&sheet, content),
        Default::default(),
    )
}

fn notifications_sheet(
    store: &Rc<Store>,
    room_id: &str,
    sheet: Rc<SheetState>,
    current: Option<&FfiRoomNotificationMode>,
    is_loading: bool,
    action: &Rc<Request<bool>>,
    success: &Rc<Signal<Option<&'static str>>>,
    error: &Rc<Signal<Option<&'static str>>>,
) -> View {
    let th = theme();
    let mut children = vec![
        Text(l10n::text("notification_settings"))
            .type_style(th.typography.title_medium)
            .font_weight(FontWeight::SEMI_BOLD)
            .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(12.0)))),
    ];
    if is_loading {
        children.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding(Dp(24.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(LoadingIndicator(None, Default::default())),
        );
    } else {
        let options: [(FfiRoomNotificationMode, Symbol, &str, &str); 3] = [
            (
                FfiRoomNotificationMode::AllMessages,
                Symbols::notifications,
                "all_messages",
                "get_notified_for_every_message",
            ),
            (
                FfiRoomNotificationMode::MentionsAndKeywordsOnly,
                Symbols::alternate_email,
                "mentions_and_keywords_only",
                "only_notify_when_mentioned_or_keywords_match",
            ),
            (
                FfiRoomNotificationMode::Mute,
                Symbols::notifications_off,
                "mute",
                "no_notifications_from_this_room",
            ),
        ];
        for (option, icon, title_key, subtitle_key) in options {
            let selected = current.map(mode_key) == Some(mode_key(&option));
            let row_store = store.clone();
            let row_action = action.clone();
            let row_success = success.clone();
            let row_error = error.clone();
            let row_room = room_id.to_string();
            let row_sheet = sheet.clone();
            let mut row_children = vec![
                Icon(icon).size(Sp(24.0)).color(if selected {
                    th.primary
                } else {
                    th.on_surface_variant
                }),
                Box(Modifier::new().width(Dp(12.0))),
                Column(Modifier::new().weight(1.0)).child((
                    Text(l10n::text(title_key))
                        .type_style(th.typography.body_large)
                        .font_weight(if selected {
                            FontWeight::BOLD
                        } else {
                            FontWeight::NORMAL
                        }),
                    Text(l10n::text(subtitle_key))
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant),
                )),
            ];
            if selected {
                row_children.push(Icon(Symbols::check).size(Sp(24.0)).color(th.primary));
            }
            children.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .min_height(Dp(72.0))
                    .background(if selected {
                        th.primary_container.with_alpha(51)
                    } else {
                        th.surface
                    })
                    .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                    .align_items(AlignItems::CENTER)
                    .clickable()
                    .on_click(move || {
                        let room = row_room.clone();
                        let option = option.clone();
                        let action = row_action.clone();
                        if perform_msg(
                            &row_store,
                            &action,
                            &row_success,
                            &row_error,
                            Some("notification_updated"),
                            Some("failed_to_update_notifications"),
                            move |core| async move {
                                core.set_room_notification_mode(room, option).await?;
                                Ok(false)
                            },
                        ) {
                            row_sheet.dismiss();
                        }
                    }))
                .with_children(row_children),
            );
        }
    }
    children.push(Box(Modifier::new().height(crate::theme::spacing::XXL)));
    ModalBottomSheet(
        sheet,
        Modifier::new(),
        Column(Modifier::new().fill_max_width()).with_children(children),
        Default::default(),
    )
}

fn report_sheet(
    store: &Rc<Store>,
    room_id: &str,
    sheet: Rc<SheetState>,
    reason: &Rc<Signal<String>>,
    category: &Rc<Signal<Option<&'static str>>>,
    action: &Rc<Request<bool>>,
    success: &Rc<Signal<Option<&'static str>>>,
    error: &Rc<Signal<Option<&'static str>>>,
) -> View {
    let th = theme();
    let selected = category.get();
    let categories: [(&'static str, &str); 4] = [
        ("spam", "spam"),
        ("abuse", "abuse"),
        ("illegal", "illegal_content"),
        ("other", "other"),
    ];
    let mut chips = Vec::new();
    for (value, label_key) in categories {
        let is_selected = selected == Some(value);
        let pick = category.clone();
        chips.push(FilterChip(
            is_selected,
            move || pick.set(Some(value)),
            Text(l10n::text(label_key)),
            is_selected.then(|| Icon(Symbols::check).size(Sp(18.0))),
            None,
            ChipConfig::default(),
        ));
    }
    let header_icon = Box(Modifier::new()
        .size(Dp(40.0), Dp(40.0))
        .clip_rounded(theme().shapes.medium)
        .background(th.error_container)
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .child(
        Icon(Symbols::warning)
            .size(Sp(20.0))
            .color(th.on_error_container),
    );
    let submit_store = store.clone();
    let submit_action = action.clone();
    let submit_success = success.clone();
    let submit_error = error.clone();
    let submit_sheet = sheet.clone();
    let submit_room = room_id.to_owned();
    let submit_reason = reason.clone();
    let submit_category = category.clone();
    let cancel = sheet.clone();
    let children: Vec<View> = vec![
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(crate::theme::spacing::SM))
        .child((
            header_icon,
            Text(l10n::text("report_room")).type_style(th.typography.title_large),
        )),
        Box(Modifier::new().height(crate::theme::spacing::SM)),
        Text(l10n::text("report_this_room_to_the_server_administrators"))
            .type_style(th.typography.body_medium)
            .color(th.on_surface_variant),
        Box(Modifier::new().height(crate::theme::spacing::LG)),
        Text(l10n::text("category"))
            .type_style(th.typography.label_large)
            .color(th.on_surface),
        Box(Modifier::new().height(crate::theme::spacing::SM)),
        FlowRow(
            Modifier::new()
                .fill_max_width()
                .gap(crate::theme::spacing::SM)
                .row_gap(crate::theme::spacing::SM),
            Default::default(),
        )
        .with_children(chips),
        Box(Modifier::new().height(crate::theme::spacing::LG)),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            reason.get(),
            {
                let r = reason.clone();
                move |v| r.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("additional_details_optional")),
                single_line: false,
                min_lines: 3,
                max_lines: 5,
                shape_radius: Some(theme().shapes.medium),
                enabled: !action.pending(),
                ..Default::default()
            },
        ),
        Box(Modifier::new().height(crate::theme::spacing::LG)),
    ];
    let confirm = Button(
        Modifier::new(),
        move || {
            let Some(selected) = submit_category.get() else {
                return;
            };
            let full = format!("[{selected}] {}", submit_reason.get());
            let room = submit_room.clone();
            if perform_msg(
                &submit_store,
                &submit_action,
                &submit_success,
                &submit_error,
                Some("room_reported"),
                Some("failed_to_report_room"),
                move |core| async move {
                    core.report_room(room, Some(full)).await?;
                    Ok(false)
                },
            ) {
                submit_sheet.dismiss();
            }
        },
        ButtonConfig {
            enabled: selected.is_some() && !action.pending(),
            colors: Some(ButtonColors {
                container_color: th.error,
                content_color: th.on_error,
                disabled_container_color: th.on_surface.with_alpha_f32(0.12),
                disabled_content_color: th.on_surface.with_alpha_f32(0.38),
            }),
            ..Default::default()
        },
        || Text(l10n::text("report")),
    );
    let buttons = Row(Modifier::new()
        .fill_max_width()
        .gap(crate::theme::spacing::SM)
        .justify_content(JustifyContent::FLEX_END))
    .child((
        OutlinedButton(
            Modifier::new(),
            move || cancel.dismiss(),
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        ),
        confirm,
    ));
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                bottom: crate::theme::spacing::XL,
                ..pad_hv(crate::theme::spacing::LG, Dp::ZERO)
            }),
    )
    .with_children(children)
    .child(buttons);
    ModalBottomSheet(
        sheet,
        Modifier::new(),
        content,
        BottomSheetConfig {
            container_color: th.surface,
            tonal_elevation: Dp::ZERO,
            ..Default::default()
        },
    )
}

fn role_name(level: i64) -> String {
    if level >= 150 {
        l10n::text("owner")
    } else if level >= 100 {
        l10n::text("admin")
    } else if level >= 50 {
        l10n::text("moderator")
    } else if level > 0 {
        l10n::text_with("role_custom_level", &[&level.to_string()])
    } else {
        l10n::text("user")
    }
}

fn info_row(key: &str, value: String, icon: Symbol) -> View {
    setting_content(
        setting_icon(icon),
        l10n::text(key),
        None,
        Some(
            Text(value)
                .type_style(theme().typography.body_medium)
                .color(theme().on_surface_variant),
        ),
    )
}

fn copy_row(key: &str, value: String, icon: Symbol) -> View {
    let copied = value.clone();
    let content = setting_content(
        setting_icon(icon),
        l10n::text(key),
        Some(setting_subtitle(value).max_lines(1).overflow_ellipsize()),
        Some(
            Icon(Symbols::content_copy)
                .size(Sp(20.0))
                .color(theme().on_surface_variant)
                .semantics(
                    repose_core::Semantics::new(repose_core::Role::Image)
                        .with_label(l10n::text("copy")),
                ),
        ),
    );
    setting_surface(content, true, move || {
        let _ = crate::platform::clipboard_write(&copied);
    })
}

fn danger_row(key: &str, icon: Symbol, enabled: bool, click: impl Fn() + 'static) -> View {
    let th = theme();
    let color = if enabled {
        th.error
    } else {
        th.error.with_alpha_f32(0.38)
    };
    ClickableSurface(
        click,
        SurfaceConfig {
            enabled,
            modifier: Modifier::new().fill_max_width(),
            shape_radius: th.shapes.medium,
            color: if enabled {
                th.surface
            } else {
                th.surface_variant
            },
            content_color: Some(color),
            ..Default::default()
        },
        || {
            setting_content(
                Icon(icon).size(Sp(24.0)).color(color),
                l10n::text(key),
                None,
                None,
            )
        },
    )
}

/// A member row whose details arrive after the list does.
///
/// The status comes from a separate profile lookup, so the row gains it once
/// the lookup answers instead of every row below it jumping.
fn member_entry<F: Fn(Panel, String) + Clone + 'static>(
    store: &Rc<Store>,
    snapshot: &sages_core::RoomInfoSnapshot,
    select: &F,
    member: &MemberSummary,
) -> View {
    let select = select.clone();
    let display = member
        .display_name
        .clone()
        .unwrap_or_else(|| member.user_id.clone());
    let pic = crate::components::avatar::palette_avatar(
        store,
        &display,
        member.avatar_url.as_deref(),
        Dp(36.0),
        &member.user_id,
    );
    let status_text = [
        member.status_emoji.as_deref(),
        member.status_text.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    let click_member = member.clone();
    let is_me = member.is_me;
    let click = Rc::new(move || {
        if !is_me {
            select(Panel::Member(click_member.clone()), String::new());
        }
    });
    let level = snapshot
        .power_levels
        .users
        .get(&member.user_id)
        .copied()
        .unwrap_or(snapshot.power_levels.users_default);
    member_row(
        display,
        member.user_id.clone(),
        status_text,
        pic,
        click,
        member.is_me,
        member.membership.clone(),
        member.call_joined_ts_ms.is_some(),
        level,
    )
}

fn member_row(
    name: String,
    user_id: String,
    status: String,
    avatar: View,
    click: Rc<dyn Fn()>,
    is_me: bool,
    membership: String,
    in_call: bool,
    power_level: i64,
) -> View {
    let th = theme();
    let mut headline: Vec<View> = vec![
        Text(name)
            .type_style(th.typography.body_large)
            .font_weight(if is_me {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            })
            .max_lines(1)
            .overflow_ellipsize()
            .modifier(Modifier::new().weight_with_fill(1.0, false)),
    ];
    let mut trailing: Vec<View> = Vec::new();
    if is_me {
        headline.push(
            Box(Modifier::new()
                .background(th.primary_container)
                .clip_rounded(th.shapes.small)
                .padding_values(PaddingValues {
                    left: Dp(6.0),
                    right: Dp(6.0),
                    top: Dp(2.0),
                    bottom: Dp(2.0),
                }))
            .child(
                Text(l10n::text("you"))
                    .type_style(th.typography.label_small)
                    .color(th.on_primary_container),
            ),
        );
    }
    if in_call {
        trailing.push(
            Row(Modifier::new()
                .background(th.primary.with_alpha_f32(0.12))
                .clip_rounded(th.shapes.small)
                .padding_values(PaddingValues {
                    left: Dp(8.0),
                    right: Dp(8.0),
                    top: Dp(4.0),
                    bottom: Dp(4.0),
                })
                .align_items(AlignItems::CENTER)
                .gap(Dp(4.0)))
            .child((
                Icon(Symbols::call).size(Sp(14.0)).color(th.primary),
                Text(l10n::text("in_call"))
                    .type_style(th.typography.label_small)
                    .color(th.primary),
            )),
        );
    }
    if power_level >= 50 {
        trailing.push(
            Text(role_name(power_level))
                .type_style(th.typography.label_small)
                .color(th.on_surface_variant),
        );
    }
    let membership_lower = membership.to_lowercase();
    if membership_lower != "join" {
        let (color, label) = match membership_lower.as_str() {
            "invite" => (th.tertiary, l10n::text("invited")),
            "ban" => (th.error, l10n::text("banned")),
            "leave" => (th.outline, l10n::text("left")),
            _ => (th.outline, membership.clone()),
        };
        trailing.push(
            Box(Modifier::new()
                .background(color.with_alpha_f32(0.1))
                .clip_rounded(th.shapes.small)
                .padding_values(PaddingValues {
                    left: Dp(8.0),
                    right: Dp(8.0),
                    top: Dp(4.0),
                    bottom: Dp(4.0),
                }))
            .child(
                Text(label)
                    .type_style(th.typography.label_small)
                    .color(color),
            ),
        );
    }
    let mut supporting: Vec<View> = Vec::new();
    if !status.is_empty() {
        supporting.push(
            Text(status)
                .type_style(th.typography.body_small)
                .color(th.on_surface)
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    supporting.push(
        Text(user_id.clone())
            .type_style(th.typography.body_small)
            .color(th.on_surface_variant)
            .max_lines(1)
            .overflow_ellipsize(),
    );
    let headline_view =
        Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).with_children(headline);
    let middle = Column(Modifier::new().weight(1.0)).child((
        headline_view,
        Column(
            Modifier::new()
                .animate_content_size(AnimationSpec::spring(SpringSpec::new(0.8, 300.0))),
        )
        .with_children(supporting),
    ));
    let trailing_view =
        Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(6.0))).with_children(trailing);
    let row_modifier = Modifier::new()
        .fill_max_width()
        .min_height(Dp(72.0))
        .padding_values(PaddingValues {
            left: Dp(16.0),
            right: Dp(16.0),
            top: Dp(8.0),
            bottom: Dp(8.0),
        })
        .align_items(AlignItems::CENTER)
        .gap(Dp(16.0));
    let row_modifier = if is_me {
        row_modifier
    } else {
        row_modifier
            .indication(repose_material::ripple::ripple(
                repose_material::ripple::RippleConfig::default(),
            ))
            .clickable()
            .on_click(move || click())
    };
    Row(row_modifier).child((avatar, middle, trailing_view))
}

fn panel_list(key: &str, entries: Vec<View>) -> View {
    panel_list_sized(key, entries, 360.0)
}

fn panel_list_sized(key: &str, entries: Vec<View>, max_height: f32) -> View {
    ScrollArea(
        Modifier::new()
            .fill_max_width()
            .max_height(Dp(max_height.max(0.0))),
        remember_scroll_state(key),
        rows(entries),
    )
}

fn allowed(action: &ActionAvailability) -> bool {
    action.presentation == ActionPresentation::Enabled
}

fn mode_key(mode: &FfiRoomNotificationMode) -> &'static str {
    match mode {
        FfiRoomNotificationMode::AllMessages => "all_messages",
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => "mentions_only",
        FfiRoomNotificationMode::Mute => "muted",
    }
}

fn toggle_tag(
    store: &Rc<Store>,
    room: &str,
    key: &str,
    icon: Symbol,
    value: bool,
    favourite: bool,
) -> View {
    let (store, room) = (store.clone(), room.to_owned());
    FilterChip(
        value,
        move || {
            let room_id = room.clone();
            let _ = store.commands.send(if favourite {
                Command::SetRoomFavourite {
                    room_id,
                    value: !value,
                }
            } else {
                Command::SetRoomLowPriority {
                    room_id,
                    value: !value,
                }
            });
        },
        Text(l10n::text(key)),
        Some(Icon(icon).size(Sp(18.0))),
        None,
        ChipConfig::default(),
    )
}

fn room_switch(
    key: &str,
    icon: Symbol,
    detail: Option<String>,
    checked: bool,
    enabled: bool,
    change: impl Fn(bool) + 'static,
) -> View {
    let th = theme();
    let label = l10n::text(key);
    let tint = |color: repose_core::Color| {
        if enabled {
            color
        } else {
            color.with_alpha_f32(0.38)
        }
    };
    ToggleableSurface(
        checked,
        change,
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width().semantics(
                repose_core::Semantics::new(repose_core::Role::Switch).with_label(label.clone()),
            ),
            enabled,
            shape_radius: th.shapes.medium,
            color: if enabled {
                th.surface
            } else {
                th.surface.with_alpha_f32(0.6)
            },
            ..Default::default()
        },
        || {
            let mut labels = vec![
                Text(label)
                    .type_style(th.typography.body_large)
                    .color(tint(th.on_surface)),
            ];
            if let Some(detail) = detail {
                labels.push(
                    Text(detail)
                        .type_style(th.typography.body_small)
                        .color(tint(th.on_surface_variant)),
                );
            }
            Row(Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER)
                .padding_values(pad_hv(Dp(16.0), Dp(12.0)))
                .gap(Dp(16.0)))
            .child((
                Icon(icon).size(Sp(24.0)).color(tint(th.on_surface_variant)),
                Column(Modifier::new().weight(1.0)).with_children(labels),
                SwitchIndicator(
                    checked,
                    SwitchConfig {
                        enabled,
                        ..Default::default()
                    },
                ),
            ))
        },
    )
}

fn privacy_row(
    store: &Rc<Store>,
    room: &str,
    key: &str,
    icon: Symbol,
    value: Option<bool>,
    default: bool,
    write: fn(&mut crate::accounts::RoomPrivacy, bool),
) -> View {
    let (store, room) = (store.clone(), room.to_owned());
    let description = if value.is_some() {
        "room_privacy_overridden"
    } else if default {
        "room_privacy_following_account_on"
    } else {
        "room_privacy_following_account_off"
    };
    let checked = value.unwrap_or(default);
    room_switch(
        key,
        icon,
        Some(l10n::text(description)),
        checked,
        true,
        move |next| store.update_room_privacy(&room, |privacy| write(privacy, next)),
    )
}

fn pick_avatar(
    store: Rc<Store>,
    request: Rc<Request<bool>>,
    room: String,
    success: Rc<Signal<Option<&'static str>>>,
    error: Rc<Signal<Option<&'static str>>>,
) {
    crate::platform::pick_file(
        "Images".into(),
        &["png", "jpg", "jpeg", "webp", "gif"],
        move |path| {
            let mime = match path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                _ => "image/png",
            };
            perform_msg(
                &store,
                &request,
                &success,
                &error,
                Some("avatar_updated"),
                Some("failed_to_update_avatar"),
                move |core| async move {
                    #[cfg(not(target_family = "wasm"))]
                    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path))
                        .await
                        .map_err(|error| FfiError::Msg(error.to_string()))?
                        .map_err(FfiError::from)?;
                    #[cfg(target_family = "wasm")]
                    let bytes = crate::platform::read_picked(&path).map_err(FfiError::from)?;
                    core.set_room_avatar(room, bytes, mime.to_owned()).await?;
                    Ok(false)
                },
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_join_rule_counts_allowed_spaces() {
        let subtitle = join_rule_subtitle(&RoomJoinRule::Restricted, 2);
        assert!(subtitle.contains('2'));
        assert!(subtitle.contains("spaces"));
        assert_eq!(
            join_rule_subtitle(&RoomJoinRule::Invite, 3),
            join_rule_room_display(&RoomJoinRule::Invite)
        );
    }
}
