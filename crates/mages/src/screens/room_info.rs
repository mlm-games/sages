use std::{future::Future, rc::Rc, sync::Arc};

use mages_core::{
    ActionAvailability, ActionPresentation, CoreClient, FfiError, FfiRoomNotificationMode,
    KnockRequestSummary, MemberSummary, RoomUpgradeLinks,
};
use repose_core::{FontWeight, TextAlign, prelude::*};
use repose_material::{Icon, Symbol, material3::*};
use repose_ui::{
    scroll::{ScrollArea, remember_scroll_state},
    *,
};

use super::layout::*;
use crate::{
    app::show_snackbar,
    components::{
        avatar::{avatar, shaped_avatar},
        core::{icon_button, list_item_divider},
    },
    l10n,
    request::Request,
    store::{Command, Route, Store},
    symbols::Symbols,
};

struct RoomDetails {
    members: Vec<MemberSummary>,
    knocks: Vec<KnockRequestSummary>,
    mode: Option<FfiRoomNotificationMode>,
    links: Option<RoomUpgradeLinks>,
}

#[derive(Clone)]
enum Panel {
    Members,
    Knocks,
    Member(MemberSummary),
    Notifications,
    Permissions,
    Addresses,
    Invite,
    EnableEncryption,
    Report,
    Leave,
}

pub fn room_info_screen(store: Rc<Store>, room_id: String) -> View {
    let snapshot = store.room_info.get().filter(|info| info.room_id == room_id);
    let refresh = {
        let (store, room) = (store.clone(), room_id.clone());
        move || {
            let _ = store.commands.send(Command::LoadRoomInfo {
                room_id: room.clone(),
            });
        }
    };
    let bar = toolbar(
        &store,
        l10n::text("room_info"),
        vec![icon_button(Symbols::refresh, refresh.clone())],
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
    let action = remember_with_key(format!("room-info:action:{room_id}"), Request::<bool>::new);
    let dialog = remember_with_key(format!("room-info:dialog:{room_id}"), DialogState::new);
    let panel = remember_with_key(format!("room-info:panel:{room_id}"), || {
        signal(None::<Panel>)
    });
    let input = remember_with_key(format!("room-info:input:{room_id}"), || {
        signal(String::new())
    });
    let name = remember_with_key(format!("room-info:name:{room_id}"), || {
        signal(snapshot.profile.name.clone())
    });
    let topic = remember_with_key(format!("room-info:topic:{room_id}"), || {
        signal(snapshot.profile.topic.clone().unwrap_or_default())
    });
    let can_invite = allowed(&snapshot.action_state.invite);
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
                refresh();
                load_details(&store, &details, room_id.clone(), can_invite);
            }
            Err(message) => show_snackbar(message),
        }
    }
    let data = details.value().and_then(Result::ok);
    let select = {
        let (panel, dialog, input) = (panel.clone(), dialog.clone(), input.clone());
        move |next, initial| {
            input.set(initial);
            panel.set(Some(next));
            dialog.show();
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
    let photo = if can_edit_avatar {
        let store = store.clone();
        let (room, action) = (room_id.clone(), action.clone());
        ZStack(Modifier::new().size(Dp(80.0), Dp(80.0))).child((
            photo,
            Box(Modifier::new()
                .absolute()
                .offset_right(Dp::ZERO)
                .offset_bottom(Dp::ZERO)
                .size(Dp(26.0), Dp(26.0))
                .clip_rounded(Dp(13.0))
                .background(theme().primary)
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER)
                .on_click(move || pick_avatar(&store, &action, &room)))
            .child(
                Icon(Symbols::photo_camera)
                    .size(Sp(15.0))
                    .color(theme().on_primary),
            ),
        ))
    } else {
        photo
    };
    let lock = profile
        .is_encrypted
        .then(|| Icon(Symbols::lock).size(Sp(16.0)).color(theme().primary))
        .unwrap_or_else(|| Box(Modifier::new()));
    let mut header = vec![
        photo,
        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
            Text(profile.name.clone())
                .size(theme().typography.headline_small)
                .font_weight(FontWeight::MEDIUM)
                .text_align(TextAlign::Center),
            lock,
        )),
    ];
    if let Some(alias) = &profile.canonical_alias {
        header.push(
            Text(alias.clone())
                .size(theme().typography.body_medium)
                .color(theme().on_surface_variant),
        );
    }
    if let Some(topic) = &profile.topic {
        header.push(
            Text(topic.clone())
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant)
                .text_align(TextAlign::Center),
        );
    }
    let mut items = vec![
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(24.0))
                .gap(Dp(6.0))
                .align_items(AlignItems::CENTER),
        )
        .with_children(header),
    ];
    if let Some(links) = data.as_ref().and_then(|data| data.links.as_ref()) {
        for (target, title) in links
            .successor
            .as_ref()
            .map(|link| (&link.room_id, "go_to_new_room"))
            .into_iter()
            .chain(
                links
                    .predecessor
                    .as_ref()
                    .map(|link| (&link.room_id, "open_previous_room")),
            )
        {
            let (target, store) = (target.clone(), store.clone());
            let button_key = title;
            let reason = if title == "go_to_new_room" {
                l10n::text("this_room_has_been_upgraded")
            } else {
                l10n::text("upgraded_from_another_room")
            };
            let action = l10n::text(title);
            items.push(Surface(
                SurfaceConfig {
                    modifier: Modifier::new().fill_max_width(),
                    color: theme().surface_container_low,
                    shape_radius: theme().shapes.medium,
                    ..Default::default()
                },
                move || {
                    Column(
                        Modifier::new()
                            .fill_max_width()
                            .padding(Dp(12.0))
                            .gap(Dp(8.0)),
                    )
                    .child((
                        Text(reason.clone())
                            .size(theme().typography.title_small)
                            .font_weight(FontWeight::MEDIUM),
                        Text(action.clone())
                            .size(theme().typography.body_medium)
                            .color(theme().on_surface_variant),
                        TextButton(
                            Modifier::new().align_self(AlignSelf::START),
                            {
                                let target = target.clone();
                                let store = store.clone();
                                move || store.open_room(&target, None)
                            },
                            ButtonConfig::default(),
                            || Text(l10n::text(button_key)),
                        ),
                    ))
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
            Symbols::star,
            entry.is_favourite,
            true,
        );
        let low = toggle_tag(
            &store,
            &room_id,
            "low_priority",
            Symbols::remove,
            entry.is_low_priority,
            false,
        );
        items.push(
            Row(Modifier::new()
                .fill_max_width()
                .justify_content(JustifyContent::CENTER)
                .gap(Dp(8.0))
                .padding(Dp(12.0)))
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
        let start = store.clone();
        items.push(group(vec![ListItem(
            l10n::text("verify_user"),
            Some(label),
            None,
            Some(Icon(Symbols::verified_user).size(Sp(24.0))),
            Some(TextButton(
                Modifier::new(),
                move || {
                    let _ = start.commands.send(Command::Verify {
                        user: user.clone(),
                        device: None,
                        incoming: None,
                    });
                },
                Default::default(),
                || Text(l10n::text("start")),
            )),
            None,
            None,
            ListItemConfig::default(),
        )]));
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
            let save = value.trim().to_owned();
            let can_save = (!save.is_empty()
                || !is_name
                    && profile
                        .topic
                        .as_ref()
                        .is_some_and(|topic| !topic.is_empty()))
                && !action.pending();
            editors.push(
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .gap(Dp(8.0))
                        .padding_values(crate::components::core::pad_v(Dp(8.0))),
                )
                .child((
                    field(key, field_state),
                    Button(
                        Modifier::new().fill_max_width(),
                        move || {
                            let (room, value) = (room.clone(), save.clone());
                            perform(&store, &action, move |core| async move {
                                if is_name {
                                    core.set_room_name(room, value).await?;
                                } else {
                                    core.set_room_topic(room, value).await?;
                                }
                                Ok(false)
                            });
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
        items.push(group(vec![nav_row(
            "profile_remove_photo",
            None,
            Symbols::delete,
            move || {
                let room = room.clone();
                perform(&store, &action, move |core| async move {
                    core.remove_room_avatar(room).await?;
                    Ok(false)
                });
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
                    action_row_with_title(title.clone(), None, None, pic, move || {
                        store.push_route(Route::SpaceDetail {
                            space_id: space.clone(),
                            name: title.clone(),
                        })
                    })
                })
                .collect(),
        ));
    }
    let mode = data.as_ref().and_then(|details| details.mode.as_ref());
    let privacy = store.room_privacy(&room_id);
    let defaults = store.settings.get();
    let mut room_options = vec![nav_row(
        "members_room",
        Some(l10n::text_with(
            "members",
            &[&profile.member_count.to_string()],
        )),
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
                    .map(|count| count.to_string())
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
        room_options.push(nav_row(
            "room_privacy_reset",
            None,
            Symbols::refresh,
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
        items.push(section("security_and_access"));
        let row = if profile.is_encrypted {
            ListItem(
                l10n::text("encryption"),
                Some(l10n::text("enabled")),
                None,
                Some(Icon(Symbols::lock)),
                None,
                None,
                None,
                Default::default(),
            )
        } else {
            let select = select.clone();
            nav_row(
                "encryption",
                Some(l10n::text("not_enabled")),
                Symbols::lock,
                move || select(Panel::EnableEncryption, String::new()),
            )
        };
        items.push(group(vec![row]));
    }
    if can_manage {
        items.push(section("permissions"));
        let level = store
            .active_user_id()
            .and_then(|user| snapshot.power_levels.users.get(&user).copied())
            .unwrap_or(snapshot.power_levels.users_default);
        let mut permissions = vec![ListItem(
            l10n::text("your_role"),
            Some(role_name(level)),
            None,
            Some(Icon(Symbols::badge).size(Sp(24.0))),
            None,
            None,
            None,
            Default::default(),
        )];
        permissions.push(list_item_divider());
        let select_permissions = select.clone();
        permissions.push(nav_row(
            "room_permissions_section",
            Some(l10n::text("configure_what_each_role_can_do")),
            Symbols::admin_panel_settings,
            move || select_permissions(Panel::Permissions, String::new()),
        ));
        permissions.push(list_item_divider());
        let select_members = select.clone();
        permissions.push(nav_row(
            "manage_roles",
            Some(l10n::text("change_member_power_levels")),
            Symbols::shield,
            move || select_members(Panel::Members, String::new()),
        ));
        permissions.push(list_item_divider());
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
    items.push(section("advanced"));
    let mut advanced = Vec::new();
    let query_room = room_id.clone();
    let search_store = store.clone();
    advanced.push(nav_row("search_room", None, Symbols::search, move || {
        search_store.open_search(Some(query_room.clone()))
    }));
    items.push(group(advanced));
    items.push(Box(Modifier::new().height(Dp(24.0))));
    let mut danger = Vec::new();
    danger.push(danger_row("report_room", Symbols::report, {
        let select = select.clone();
        move || select(Panel::Report, String::new())
    }));
    danger.push(danger_row("leave_room", Symbols::exit_to_app, {
        let select = select.clone();
        move || select(Panel::Leave, String::new())
    }));
    items.push(group(danger));
    let frame = page(
        bar,
        scrolling(
            &format!("room-info:scroll:{room_id}"),
            Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(items),
        ),
        None,
    );
    let Some(panel_type) = panel.get() else {
        return frame;
    };
    let submit = |label: &str, enabled, task: Arc<dyn Fn(Arc<CoreClient>) -> Job + Send + Sync>| {
        let (store, action, dialog) = (store.clone(), action.clone(), dialog.clone());
        button(l10n::text(label), enabled && !action.pending(), move || {
            let task = task.clone();
            if perform(&store, &action, move |core| task(core)) {
                dialog.dismiss();
            }
        })
    };
    let submit_with_icon =
        |label: &str, icon, enabled, task: Arc<dyn Fn(Arc<CoreClient>) -> Job + Send + Sync>| {
            let (store, action, dialog) = (store.clone(), action.clone(), dialog.clone());
            super::layout::button_with_icon(
                l10n::text(label),
                icon,
                enabled && !action.pending(),
                move || {
                    let task = task.clone();
                    if perform(&store, &action, move |core| task(core)) {
                        dialog.dismiss();
                    }
                },
            )
        };
    let no_button = || Box(Modifier::new());
    let (title, body, confirm) = match panel_type {
        Panel::Members => {
            let mut entries = Vec::new();
            if can_invite {
                let select = select.clone();
                entries.push(nav_row("invite", None, Symbols::person_add, move || {
                    select(Panel::Invite, String::new())
                }));
            }
            if let Some(data) = &data {
                for member in &data.members {
                    let member = member.clone();
                    let display = member
                        .display_name
                        .clone()
                        .unwrap_or_else(|| member.user_id.clone());
                    let select = select.clone();
                    let pic = avatar(
                        &store,
                        &display,
                        member.avatar_url.as_deref(),
                        Dp(40.0),
                        theme().primary_container,
                        theme().on_primary_container,
                    );
                    entries.push(action_row_with_title(
                        display,
                        None,
                        Some(member.user_id.clone()),
                        pic,
                        move || select(Panel::Member(member.clone()), String::new()),
                    ));
                }
            }
            if details.pending() {
                entries.push(LinearProgressIndicator(None, Default::default()));
            }
            (
                "members_room",
                panel_list("room-info:member-list", entries),
                no_button(),
            )
        }
        Panel::Member(member) => {
            let mut entries =
                vec![Text(member.user_id.clone()).size(theme().typography.body_medium)];
            if !member.is_me {
                let (id, store, dialog) = (member.user_id.clone(), store.clone(), dialog.clone());
                entries.push(nav_row(
                    "verify_user",
                    None,
                    Symbols::verified_user,
                    move || {
                        let _ = store.commands.send(Command::Verify {
                            user: id.clone(),
                            device: None,
                            incoming: None,
                        });
                        dialog.dismiss();
                    },
                ));
            }
            ("people", rows(entries), no_button())
        }
        Panel::Knocks => {
            let mut entries = Vec::new();
            for knock in data.as_ref().into_iter().flat_map(|data| &data.knocks) {
                let name = knock
                    .display_name
                    .as_deref()
                    .unwrap_or(&knock.user_id)
                    .to_owned();
                let accept = {
                    let (room, user) = (room_id.clone(), knock.user_id.clone());
                    submit_with_icon(
                        "accept",
                        Symbols::check,
                        true,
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
                    let (room, user) = (room_id.clone(), knock.user_id.clone());
                    submit_with_icon(
                        "decline",
                        Symbols::close,
                        true,
                        Arc::new(move |core| {
                            let (room, user) = (room.clone(), user.clone());
                            Box::pin(async move {
                                core.decline_knock_request(room, user, None).await?;
                                Ok(false)
                            })
                        }),
                    )
                };
                entries.push(ListItem(
                    name,
                    knock.reason.clone(),
                    None,
                    None,
                    Some(Row(Modifier::new().gap(Dp(8.0))).child((accept, decline))),
                    None,
                    None,
                    Default::default(),
                ));
            }
            if entries.is_empty() {
                entries.push(Text(l10n::text("no_pending_requests")));
            }
            (
                "knock_requests",
                panel_list("room-info:knock-list", entries),
                no_button(),
            )
        }
        Panel::Notifications => {
            let entries = [
                FfiRoomNotificationMode::AllMessages,
                FfiRoomNotificationMode::MentionsAndKeywordsOnly,
                FfiRoomNotificationMode::Mute,
            ]
            .into_iter()
            .map(|option| {
                let (store, action, dialog, room) = (
                    store.clone(),
                    action.clone(),
                    dialog.clone(),
                    room_id.clone(),
                );
                action_row(
                    l10n::text(mode_key(&option)),
                    None,
                    if mode.map(mode_key) == Some(mode_key(&option)) {
                        Symbols::check_circle
                    } else {
                        Symbols::circle
                    },
                    move || {
                        let (room, option) = (room.clone(), option.clone());
                        if perform(&store, &action, move |core| async move {
                            core.set_room_notification_mode(room, option).await?;
                            Ok(false)
                        }) {
                            dialog.dismiss();
                        }
                    },
                )
            })
            .collect();
            ("notifications", rows(entries), no_button())
        }
        Panel::Permissions => {
            let levels = &snapshot.power_levels;
            let mut entries = vec![
                format!(
                    "{}: {}",
                    l10n::text("admin"),
                    levels.users.values().filter(|level| **level >= 100).count()
                ),
                format!(
                    "{}: {}",
                    l10n::text("moderator"),
                    levels
                        .users
                        .values()
                        .filter(|level| **level >= 50 && **level < 100)
                        .count()
                ),
                format!(
                    "{}: {}",
                    l10n::text("user"),
                    levels.users.values().filter(|level| **level < 50).count()
                ),
            ];
            entries.push(format!("{}: {}", l10n::text("invite"), levels.invite));
            entries.push(format!("{}: {}", l10n::text("kick"), levels.kick));
            entries.push(format!("{}: {}", l10n::text("ban"), levels.ban));
            entries.push(format!("{}: {}", l10n::text("redact"), levels.redact));
            (
                "permissions",
                Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(
                    entries
                        .into_iter()
                        .map(|text| Text(text))
                        .collect::<Vec<_>>(),
                ),
                no_button(),
            )
        }
        Panel::Addresses => {
            let room = room_id.clone();
            let aliases = profile.alt_aliases.clone();
            let alias = input.get().trim().to_owned();
            let valid = alias.is_empty() || (alias.starts_with('#') && alias.contains(':'));
            let save = submit(
                "save",
                can_manage && valid,
                Arc::new(move |core| {
                    let (room, alias, aliases) = (room.clone(), alias.clone(), aliases.clone());
                    Box::pin(async move {
                        core.set_room_canonical_alias(
                            room,
                            (!alias.is_empty()).then_some(alias),
                            aliases,
                        )
                        .await?;
                        Ok(false)
                    })
                }),
            );
            let mut entries = if can_manage {
                vec![field("address", &input)]
            } else {
                vec![Text(input.get())]
            };
            entries.extend(profile.alt_aliases.iter().cloned().map(Text));
            (
                "room_addresses",
                rows(entries),
                if can_manage { save } else { no_button() },
            )
        }
        Panel::Invite => {
            let room = room_id.clone();
            let user = input.get().trim().to_owned();
            let send = submit(
                "invite",
                can_invite && user.starts_with('@') && user.contains(':'),
                Arc::new(move |core| {
                    let (room, user) = (room.clone(), user.clone());
                    Box::pin(async move {
                        core.invite_user(room, user).await?;
                        Ok(false)
                    })
                }),
            );
            ("invite", field("user_id", &input), send)
        }
        Panel::EnableEncryption => {
            let room = room_id.clone();
            let enable = submit(
                "enable",
                can_manage,
                Arc::new(move |core| {
                    let room = room.clone();
                    Box::pin(async move {
                        core.enable_room_encryption(room).await?;
                        Ok(false)
                    })
                }),
            );
            (
                "encryption",
                Text(l10n::text("enable_encryption_warning")),
                enable,
            )
        }
        Panel::Report => {
            let (room, reason) = (room_id.clone(), input.get().trim().to_owned());
            let report = submit(
                "report",
                true,
                Arc::new(move |core| {
                    let (room, reason) = (room.clone(), reason.clone());
                    Box::pin(async move {
                        core.report_room(room, (!reason.is_empty()).then_some(reason))
                            .await?;
                        Ok(false)
                    })
                }),
            );
            (
                "report_room",
                field("why_are_you_reporting_this", &input),
                report,
            )
        }
        Panel::Leave => {
            let leave = submit(
                "leave",
                true,
                Arc::new(move |core| {
                    let room = room_id.clone();
                    Box::pin(async move {
                        core.leave_room(room).await?;
                        Ok(true)
                    })
                }),
            );
            ("leave_room", Text(l10n::text("leave_rooms_warning")), leave)
        }
    };
    stacked(frame, form(dialog, l10n::text(title), body, confirm))
}

type Job = std::pin::Pin<Box<dyn Future<Output = Result<bool, FfiError>> + Send>>;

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

fn load_details(store: &Store, request: &Request<RoomDetails>, room: String, can_invite: bool) {
    request.start(store, move |core| async move {
        let (members, mode, links) = tokio::join!(
            core.list_members(room.clone()),
            core.room_notification_mode(room.clone()),
            core.room_upgrade_links(room.clone()),
        );
        let knocks = if can_invite {
            core.list_knock_requests(room).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(RoomDetails {
            members: members?,
            knocks,
            mode: mode.ok().flatten(),
            links,
        })
    });
}

fn group(items: Vec<View>) -> View {
    let mut separated = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            separated.push(list_item_divider());
        }
        separated.push(item);
    }
    Box(Modifier::new()
        .fill_max_width()
        .padding_values(crate::components::core::pad_hv(Dp(12.0), Dp(4.0))))
    .child(
        Column(
            Modifier::new()
                .fill_max_width()
                .clip_rounded(theme().shapes.medium)
                .background(theme().surface_container_low),
        )
        .with_children(separated),
    )
}

fn nav_row(key: &str, detail: Option<String>, icon: Symbol, click: impl Fn() + 'static) -> View {
    action_row_with_title(
        l10n::text(key),
        None,
        detail,
        Icon(icon).size(Sp(24.0)),
        click,
    )
}

fn role_name(level: i64) -> String {
    if level >= 100 {
        l10n::text("admin")
    } else if level >= 50 {
        l10n::text("moderator")
    } else if level > 0 {
        l10n::text_with("role_custom_level", &[&level.to_string()])
    } else {
        l10n::text("user")
    }
}

fn danger_row(key: &str, icon: Symbol, click: impl Fn() + 'static) -> View {
    let colors = ListItemColors {
        headline_color: theme().error,
        leading_icon_color: theme().error,
        ..Default::default()
    };
    ListItem(
        l10n::text(key),
        None,
        None,
        Some(Icon(icon).size(Sp(24.0)).color(theme().error)),
        None,
        Some(Rc::new(click)),
        None,
        ListItemConfig {
            colors,
            ..Default::default()
        },
    )
}

fn panel_list(key: &str, entries: Vec<View>) -> View {
    ScrollArea(
        Modifier::new().fill_max_width().max_height(Dp(360.0)),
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
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => "mentions_and_keywords_only",
        FfiRoomNotificationMode::Mute => "mute",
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
        "room_privacy_room_override"
    } else if default {
        "room_privacy_account_on"
    } else {
        "room_privacy_account_off"
    };
    let control = Switch(
        value.unwrap_or(default),
        move |checked| store.update_room_privacy(&room, |privacy| write(privacy, checked)),
        Default::default(),
    );
    ListItem(
        l10n::text(key),
        Some(l10n::text(description)),
        None,
        Some(Icon(icon).size(Sp(24.0))),
        Some(control),
        None,
        None,
        Default::default(),
    )
}

fn pick_avatar(store: &Store, request: &Request<bool>, room: &str) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
        .pick_file()
    else {
        return;
    };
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
    let room = room.to_owned();
    perform(store, request, move |core| async move {
        let bytes = tokio::task::spawn_blocking(move || std::fs::read(path))
            .await
            .map_err(|error| FfiError::Msg(error.to_string()))?
            .map_err(FfiError::from)?;
        core.set_room_avatar(room, bytes, mime.to_owned()).await?;
        Ok(false)
    });
}
