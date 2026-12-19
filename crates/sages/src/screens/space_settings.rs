use std::{future::Future, rc::Rc, sync::Arc};

use repose_core::{FontWeight, prelude::*};
use repose_material::{Icon, Symbol, material3::*};
use repose_ui::{
    scroll::{ScrollArea, remember_scroll_state},
    *,
};
use sages_core::{
    ActionAvailability, ActionPresentation, CoreClient, FfiError, FfiRoomNotificationMode,
    MemberSummary, RoomJoinRule, SpaceChildInfo,
};

use super::layout::*;
use crate::{
    app::show_snackbar,
    components::{
        avatar::avatar,
        core::{icon_button, list_item_divider, pad_hv},
    },
    l10n,
    request::Request,
    store::{Command, Store},
    symbols::Symbols,
};

#[derive(Clone, Copy)]
enum Action {
    Details,
    RemovePhoto,
    People,
    Notifications,
    Roles,
    NewRoom,
    AddRooms,
    Invite,
    Leave,
    MemberRole,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct NotificationScope {
    mode: FfiRoomNotificationMode,
    rooms: Vec<String>,
}

fn notification_scopes(json: &str) -> std::collections::HashMap<String, NotificationScope> {
    let Ok(values) =
        serde_json::from_str::<std::collections::HashMap<String, serde_json::Value>>(json)
    else {
        return std::collections::HashMap::new();
    };
    values
        .into_iter()
        .filter_map(|(key, value)| {
            serde_json::from_value::<NotificationScope>(value)
                .ok()
                .map(|scope| (key, scope))
        })
        .collect()
}

struct NotificationCascade {
    space_updated: bool,
    failed: usize,
    applied: Vec<String>,
}

async fn cascade_notification_mode(
    core: &CoreClient,
    space_id: &str,
    mode: FfiRoomNotificationMode,
    previous: Option<NotificationScope>,
    current_space_mode: Option<FfiRoomNotificationMode>,
) -> Result<NotificationCascade, FfiError> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut pending = std::collections::VecDeque::new();
    pending.push_back(space_id.to_owned());
    let mut descendants: Vec<String> = Vec::new();
    while let Some(id) = pending.pop_front() {
        let mut from: Option<String> = None;
        loop {
            let page = core
                .space_hierarchy(id.clone(), from.clone(), 100, Some(1), false)
                .await?;
            for child in &page.children {
                if child.room_id == id || !seen.insert(child.room_id.clone()) {
                    continue;
                }
                descendants.push(child.room_id.clone());
                if child.is_space {
                    pending.push_back(child.room_id.clone());
                }
            }
            match page.next_batch {
                Some(next) if Some(next.clone()) != from => from = Some(next),
                _ => break,
            }
        }
    }
    let space_updated = core
        .set_room_notification_mode(space_id.to_owned(), mode.clone())
        .await
        .is_ok();
    let previous_mode = previous
        .as_ref()
        .map(|scope| scope.mode.clone())
        .or(current_space_mode);
    let mut failed = 0usize;
    let mut applied: Vec<String> = Vec::new();
    for room_id in descendants {
        let current = match core
            .user_defined_room_notification_mode(room_id.clone())
            .await
        {
            Ok(mode) => mode,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        let owned_before = match (previous_mode.as_ref(), current.as_ref()) {
            (Some(a), Some(b)) => mode_key(a) == mode_key(b),
            (None, None) => true,
            _ => false,
        };
        if !owned_before && current.is_some() {
            continue;
        }
        match core
            .set_room_notification_mode(room_id.clone(), mode.clone())
            .await
        {
            Ok(()) => applied.push(room_id),
            Err(_) => failed += 1,
        }
    }
    Ok(NotificationCascade {
        space_updated,
        failed,
        applied,
    })
}

pub fn space_settings_screen(store: Rc<Store>, space_id: String, fallback: String) -> View {
    let snapshot = store
        .room_info
        .get()
        .filter(|info| info.room_id == space_id);
    let data = remember_with_key(
        format!("space-settings:load:{space_id}"),
        Request::<(Vec<MemberSummary>, Option<FfiRoomNotificationMode>)>::new,
    );
    let mutation = remember_with_key(
        format!("space-settings:save:{space_id}"),
        Request::<bool>::new,
    );
    let action_success =
        remember_with_key(format!("space-settings:action-success:{space_id}"), || {
            signal(None::<&'static str>)
        });
    let action_error = remember_with_key(format!("space-settings:action-error:{space_id}"), || {
        signal(None::<&'static str>)
    });
    let children_request = remember_with_key(
        format!("space-settings:children:{space_id}"),
        Request::<Vec<SpaceChildInfo>>::new,
    );
    let dialog = remember_with_key(
        format!("space-settings:dialog:{space_id}"),
        DialogState::new,
    );
    let current = remember_with_key(format!("space-settings:action:{space_id}"), || {
        signal(None::<Action>)
    });
    let name = remember_with_key(format!("space-settings:name:{space_id}"), || {
        signal(String::new())
    });
    let topic = remember_with_key(format!("space-settings:topic:{space_id}"), || {
        signal(String::new())
    });
    let alias = remember_with_key(format!("space-settings:alias:{space_id}"), || {
        signal(String::new())
    });
    let user = remember_with_key(format!("space-settings:user:{space_id}"), || {
        signal(String::new())
    });
    let level = remember_with_key(format!("space-settings:level:{space_id}"), || {
        signal(String::new())
    });
    let selected = remember_with_key(format!("space-settings:rooms:{space_id}"), || {
        signal(Vec::<String>::new())
    });
    let allowed_spaces = remember_with_key(format!("space-settings:allowed:{space_id}"), || {
        signal(Vec::<String>::new())
    });
    let allowed_request = remember_with_key(
        format!("space-settings:allowed-request:{space_id}"),
        Request::<Vec<String>>::new,
    );
    if allowed_request.value().is_none() && !allowed_request.pending() {
        let room = space_id.clone();
        allowed_request.start(&store, move |client| async move {
            client.room_join_rule_allow_list(room).await
        });
    }
    if let Some(result) = allowed_request.take() {
        allowed_spaces.set(result.map(|value| (*value).clone()).unwrap_or_default());
    }
    let join_rule_picker_state = remember_with_key(
        format!("space-settings:join-rule-picker:{space_id}"),
        || SheetState::new(Dp(480.0)),
    );
    let pending_join_rule = remember_with_key(
        format!("space-settings:pending-join-rule:{space_id}"),
        || signal(None::<RoomJoinRule>),
    );
    let picked_spaces =
        remember_with_key(format!("space-settings:picked-spaces:{space_id}"), || {
            signal(Vec::<String>::new())
        });
    if data.value().is_none() && !data.pending() {
        load_data(&data, &store, &space_id);
    }
    if children_request.value().is_none() && !children_request.pending() {
        load_children(&children_request, &store, &space_id);
    }
    if let Some(result) = mutation.take() {
        match result {
            Ok(left) if *left => {
                let account = store.active_account.get().unwrap_or_default();
                let mut scopes =
                    notification_scopes(&store.settings.get().space_notification_scopes_json);
                if scopes.remove(&format!("{account}:{space_id}")).is_some() {
                    let json = serde_json::to_string(&scopes).unwrap_or_default();
                    store.update_settings(|settings| {
                        settings.space_notification_scopes_json = json;
                    });
                }
                let _ = store.commands.send(Command::LoadSpaces);
                store.pop_route();
                if matches!(store.current_route(), Some(crate::store::Route::SpaceDetail { space_id: id, .. }) if id == space_id)
                {
                    store.pop_route();
                }
            }
            Ok(_) => {
                if let Some(key) = action_success.get() {
                    action_success.set(None);
                    show_snackbar(l10n::text(key));
                }
                allowed_request.clear();
                reload(&store, &data, &children_request, &space_id);
            }
            Err(message) => {
                let shown = crate::components::core::user_message(&message, action_error.get());
                action_success.set(None);
                action_error.set(None);
                show_snackbar(shown);
                allowed_request.clear();
                reload(&store, &data, &children_request, &space_id);
            }
        }
    }
    let busy = mutation.pending();
    let open = {
        let (dialog, current) = (dialog.clone(), current.clone());
        move |action| {
            current.set(Some(action));
            dialog.show();
        }
    };
    let bar = toolbar(
        &store,
        l10n::text("space_settings"),
        vec![
            IconButton(
                Icon(Symbols::refresh).size(Sp(24.0)),
                {
                    let (store, data, room) = (store.clone(), data.clone(), space_id.clone());
                    let children = children_request.clone();
                    let allowed = allowed_request.clone();
                    move || {
                        allowed.clear();
                        reload(&store, &data, &children, &room)
                    }
                },
                IconButtonConfig {
                    enabled: !store.room_info_loading.get() && !data.pending(),
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("refresh"))),
        ],
    );
    let join_rule = snapshot.as_ref().and_then(|info| info.join_rule.clone());
    let profile = snapshot.as_ref().map(|info| &info.profile);
    let perms = snapshot.as_ref().map(|info| &info.action_state);
    let edit_name = perms.is_some_and(|p| allowed(&p.edit_name));
    let edit_topic = perms.is_some_and(|p| allowed(&p.edit_topic));
    let edit_photo = perms.is_some_and(|p| allowed(&p.edit_avatar));
    let manage = perms.is_some_and(|p| allowed(&p.manage_settings));
    let add_rooms = perms.is_some_and(|p| allowed(&p.space_child));
    let invite_users = perms.is_some_and(|p| allowed(&p.invite));
    let members_and_mode = data.value().and_then(Result::ok);
    let members = members_and_mode
        .as_ref()
        .map(|data| data.0.as_slice())
        .unwrap_or_default();
    let mode = members_and_mode.as_ref().and_then(|data| data.1.as_ref());
    let scope_key = format!(
        "{}:{space_id}",
        store.active_account.get().unwrap_or_default()
    );
    let cascade_request = remember_with_key(
        format!("space-settings:notify-cascade:{space_id}"),
        Request::<NotificationCascade>::new,
    );
    let pending_notification_mode =
        remember_with_key(format!("space-settings:notify-pending:{space_id}"), || {
            signal(None::<FfiRoomNotificationMode>)
        });
    let notification_mode_override =
        remember_with_key(format!("space-settings:notify-shown:{space_id}"), || {
            signal(None::<FfiRoomNotificationMode>)
        });
    let shown_data = remember_with_key("space-settings:notify-data", || {
        std::cell::Cell::new(None::<usize>)
    });
    if let Some(loaded) = members_and_mode.as_ref() {
        let ptr = Rc::as_ptr(loaded) as *const () as usize;
        if shown_data.get() != Some(ptr) {
            shown_data.set(Some(ptr));
            notification_mode_override.set(None);
        }
    }
    match cascade_request.take() {
        Some(Ok(result)) => {
            if let Some(chosen) = pending_notification_mode.get() {
                let mut scopes =
                    notification_scopes(&store.settings.get().space_notification_scopes_json);
                scopes.insert(
                    scope_key.clone(),
                    NotificationScope {
                        mode: chosen.clone(),
                        rooms: result.applied.clone(),
                    },
                );
                let json = serde_json::to_string(&scopes).unwrap_or_default();
                store.update_settings(|settings| settings.space_notification_scopes_json = json);
                if result.space_updated {
                    notification_mode_override.set(Some(chosen));
                }
            }
            if !result.space_updated {
                show_snackbar(l10n::text("failed_to_update_notifications"));
            } else if result.failed == 0 {
                show_snackbar(l10n::text("notification_updated"));
            } else {
                show_snackbar(l10n::text_with(
                    "notifications_partially_updated",
                    &[&result.failed.to_string()],
                ));
            }
            pending_notification_mode.set(None);
        }
        Some(Err(_)) => {
            show_snackbar(l10n::text("failed_to_update_notifications"));
            pending_notification_mode.set(None);
        }
        None => {}
    }
    let mut items = Vec::new();
    if busy || data.pending() || children_request.pending() {
        items.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp::ZERO)))
            .child(WavyProgressIndicator(
                None,
                WavyProgressIndicatorConfig {
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
            )),
        );
    }
    if let Some(profile) = profile {
        let picture = avatar(
            &store,
            &profile.name,
            profile.avatar_url.as_deref(),
            Dp(48.0),
            theme().primary_container,
            theme().on_primary_container,
        );
        let picture = if edit_photo {
            let store = store.clone();
            let room = space_id.clone();
            let action = mutation.clone();
            ZStack(Modifier::new().size(Dp(48.0), Dp(48.0))).child((
                picture,
                Box(Modifier::new()
                    .absolute()
                    .offset_right(Dp::ZERO)
                    .offset_bottom(Dp::ZERO)
                    .size(Dp(20.0), Dp(20.0))
                    .clip_rounded(Dp(10.0))
                    .background(theme().primary)
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER)
                    .on_click(move || pick_avatar(store.clone(), action.clone(), room.clone())))
                .child(
                    Icon(Symbols::photo_camera)
                        .size(Sp(12.0))
                        .color(theme().on_primary),
                ),
            ))
        } else {
            picture
        };
        let name = profile.name.clone();
        let members = l10n::text_with("members", &[&profile.member_count.to_string()]);
        items.push(Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width().padding(Dp(16.0)),
                color: theme().surface_container_low,
                shape_radius: Dp(16.0),
                ..Default::default()
            },
            move || {
                Row(Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .gap(Dp(16.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    picture.clone(),
                    Column(Modifier::new().weight(1.0)).child((
                        Text(name.clone())
                            .size(theme().typography.title_medium)
                            .font_weight(FontWeight::BOLD),
                        Text(members.clone())
                            .size(theme().typography.body_small)
                            .color(theme().on_surface_variant),
                    )),
                ))
            },
        ));
    } else if !store.room_info_loading.get() {
        items.push(
            Text(fallback)
                .size(theme().typography.title_medium)
                .modifier(Modifier::new().padding(Dp(16.0))),
        );
    }
    items.push(
        Text(l10n::text("actions"))
            .size(theme().typography.title_small)
            .color(theme().primary)
            .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0)))),
    );
    if let Some(profile) = profile.filter(|_| edit_name || edit_topic || manage) {
        let open = open.clone();
        let fields = (name.clone(), topic.clone(), alias.clone());
        let values = (
            profile.name.clone(),
            profile.topic.clone().unwrap_or_default(),
            profile.canonical_alias.clone().unwrap_or_default(),
        );
        items.push(row(
            "edit_details",
            Some(l10n::text("name_topic_and_address")),
            Symbols::edit,
            !busy,
            move || {
                fields.0.set(values.0.clone());
                fields.1.set(values.1.clone());
                fields.2.set(values.2.clone());
                open(Action::Details);
            },
        ));
    }
    if edit_photo && profile.is_some_and(|profile| profile.avatar_url.is_some()) {
        let open = open.clone();
        items.push(row(
            "profile_remove_photo",
            None,
            Symbols::delete,
            !busy,
            move || open(Action::RemovePhoto),
        ));
    }
    let count = profile
        .map(|p| p.member_count)
        .unwrap_or(members.len() as u64);
    items.push(row(
        "people",
        Some(l10n::text_with("members", &[&count.to_string()])),
        Symbols::group,
        true,
        {
            let open = open.clone();
            move || open(Action::People)
        },
    ));
    items.push(row(
        "notifications",
        Some(l10n::text(mode.map(mode_display_key).unwrap_or("default"))),
        Symbols::notifications,
        !busy,
        {
            let open = open.clone();
            move || open(Action::Notifications)
        },
    ));
    if manage {
        let open = open.clone();
        items.push(row(
            "roles_and_permissions",
            Some(l10n::text("who_can_change_what")),
            Symbols::admin_panel_settings,
            !busy,
            move || open(Action::Roles),
        ));
    }
    let denied = || l10n::text("you_don_t_have_permission_to_change_this");
    let space_child_reason = perms
        .and_then(|p| p.space_child.reason.clone())
        .unwrap_or_else(denied);
    let invite_reason = perms
        .and_then(|p| p.invite.reason.clone())
        .unwrap_or_else(denied);
    items.push(
        row(
            "new_room_in_this_space",
            Some(if add_rooms {
                l10n::text("create_a_room_inside_this_space")
            } else {
                space_child_reason.clone()
            }),
            Symbols::add_comment,
            true,
            {
                let (open, name, topic) = (open.clone(), name.clone(), topic.clone());
                move || {
                    if !(add_rooms && !busy) {
                        return;
                    }
                    name.set(String::new());
                    topic.set(String::new());
                    open(Action::NewRoom);
                }
            },
        )
        .modifier(Modifier::new().alpha(if add_rooms { 1.0 } else { 0.5 })),
    );
    items.push(
        row(
            "add_rooms",
            Some(if add_rooms {
                l10n::text("add_existing_rooms_to_this_space")
            } else {
                space_child_reason.clone()
            }),
            Symbols::add,
            true,
            {
                let (open, selected) = (open.clone(), selected.clone());
                move || {
                    if !(add_rooms && !busy) {
                        return;
                    }
                    selected.set(Vec::new());
                    open(Action::AddRooms);
                }
            },
        )
        .modifier(Modifier::new().alpha(if add_rooms { 1.0 } else { 0.5 })),
    );
    items.push(
        row(
            "invite_users",
            Some(if invite_users {
                l10n::text("invite_users_to_this_space")
            } else {
                invite_reason.clone()
            }),
            Symbols::person_add,
            true,
            {
                let (open, user) = (open.clone(), user.clone());
                move || {
                    if !(invite_users && !busy) {
                        return;
                    }
                    user.set(String::new());
                    open(Action::Invite);
                }
            },
        )
        .modifier(Modifier::new().alpha(if invite_users { 1.0 } else { 0.5 })),
    );
    items.push(list_item_divider());
    items.push(danger_row(
        "leave_space",
        Symbols::exit_to_app,
        !busy,
        move || open(Action::Leave),
    ));

    if manage {
        items.push(list_item_divider());
        items.push(section_title(l10n::text("who_can_join")));
        let value = match &join_rule {
            Some(rule) => format!(
                "{} ({})",
                join_rule_name(rule.clone()),
                join_rule_label(rule.clone(), false)
            ),
            None => String::new(),
        };
        let expanded =
            remember_with_key(format!("space:settings:join-expanded:{space_id}"), || {
                signal(false)
            });
        let is_expanded = expanded.get();
        let join_menu_state = remember_with_key(
            format!("space:settings:join-menu:{space_id}"),
            MenuState::new,
        );
        let mut menu_items = Vec::new();
        for option in [
            RoomJoinRule::Public,
            RoomJoinRule::Invite,
            RoomJoinRule::Knock,
            RoomJoinRule::Restricted,
            RoomJoinRule::KnockRestricted,
        ] {
            let st = store.clone();
            let sid = space_id.clone();
            let mutation = mutation.clone();
            let expanded = expanded.clone();
            let pending_join_rule = pending_join_rule.clone();
            let picked_spaces = picked_spaces.clone();
            let picker_state = join_rule_picker_state.clone();
            let allowed_spaces = allowed_spaces.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            let dialog = dialog.clone();
            menu_items.push(DropdownMenuEntry::Item(DropdownMenuItem::new(
                join_rule_label(option.clone(), true),
                move || {
                    expanded.set(false);
                    if matches!(
                        option,
                        RoomJoinRule::Restricted | RoomJoinRule::KnockRestricted
                    ) {
                        picked_spaces.set(allowed_spaces.get().clone());
                        pending_join_rule.set(Some(option.clone()));
                        picker_state.show();
                        return;
                    }
                    let (sid, option) = (sid.clone(), option.clone());
                    start_msg(
                        &st,
                        &mutation,
                        &dialog,
                        &success,
                        &error,
                        None,
                        Some("could_not_update_who_can_join_try_again"),
                        move |core| async move {
                            core.set_room_join_rule(sid, option, vec![]).await?;
                            Ok(false)
                        },
                    );
                },
            )));
        }
        items.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(4.0))))
            .child(ExposedDropdownMenuBox(
                is_expanded,
                {
                    let expanded = expanded.clone();
                    move |open| expanded.set(open)
                },
                OutlinedTextField(
                    Modifier::new().fill_max_width(),
                    value,
                    |_| {},
                    OutlinedTextFieldConfig {
                        label: Some(l10n::text("access")),
                        read_only: true,
                        single_line: true,
                        trailing_icon: Some(
                            Icon(Symbols::arrow_drop_down)
                                .size(Sp(24.0))
                                .color(theme().on_surface_variant),
                        ),
                        ..Default::default()
                    },
                ),
                join_menu_state,
                Modifier::new(),
                Modifier::new(),
                menu_items,
                DropdownMenuConfig::default(),
            )),
        );
    }

    items.push(list_item_divider());
    let children = children_request
        .value()
        .and_then(Result::ok)
        .map(|children| children.as_ref().clone())
        .unwrap_or_default();
    items.push(section_title(l10n::text_with(
        "rooms_in_space_count",
        &[&children.len().to_string()],
    )));
    if children.is_empty() && !busy {
        items.push(
            Text(l10n::text("no_rooms_in_this_space_yet"))
                .size(theme().typography.body_medium)
                .color(theme().on_surface_variant)
                .modifier(Modifier::new().padding(Dp(16.0))),
        );
    }
    for child in children {
        let name = child
            .name
            .clone()
            .or(child.alias.clone())
            .unwrap_or_else(|| child.room_id.clone());
        let pic = avatar(
            &store,
            &name,
            child.avatar_url.as_deref(),
            Dp(40.0),
            theme().primary_container,
            theme().on_primary_container,
        );
        let remove_store = store.clone();
        let remove_mutation = mutation.clone();
        let (remove_success, remove_error) = (action_success.clone(), action_error.clone());
        let remove_dialog = dialog.clone();
        let sid = space_id.clone();
        let rid = child.room_id.clone();
        items.push(ListItem(
            name.clone(),
            child.topic.clone(),
            None,
            Some(pic),
            Some(IconButton(
                Icon(Symbols::cancel).size(Sp(24.0)).color(theme().error),
                move || {
                    let (sid, rid) = (sid.clone(), rid.clone());
                    start_msg(
                        &remove_store,
                        &remove_mutation,
                        &remove_dialog,
                        &remove_success,
                        &remove_error,
                        Some("room_removed_from_space"),
                        Some("failed_to_remove_room"),
                        move |core| async move {
                            core.space_remove_child(sid, rid).await?;
                            Ok(false)
                        },
                    );
                },
                IconButtonConfig::default(),
            )),
            None,
            None,
            ListItemConfig::default(),
        ));
    }

    let join_rule_picker =
        if pending_join_rule.get().is_some() || join_rule_picker_state.is_visible() {
            let rule = pending_join_rule
                .get()
                .clone()
                .unwrap_or(RoomJoinRule::Restricted);
            let st = store.clone();
            let mutation = mutation.clone();
            let sid = space_id.clone();
            let picker_state = join_rule_picker_state.clone();
            let pending = pending_join_rule.clone();
            let (success, error) = (action_success.clone(), action_error.clone());
            let dialog = dialog.clone();
            super::room_info::join_rule_space_picker_sheet(
                join_rule_picker_state.clone(),
                rule.clone(),
                store.spaces.get(),
                picked_spaces.clone(),
                Rc::new(move |ids| {
                    let sid = sid.clone();
                    let rule = rule.clone();
                    start_msg(
                        &st,
                        &mutation,
                        &dialog,
                        &success,
                        &error,
                        None,
                        Some("could_not_update_who_can_join_try_again"),
                        move |core| async move {
                            core.set_room_join_rule(sid, rule, ids).await?;
                            Ok(false)
                        },
                    );
                    pending.set(None);
                    picker_state.dismiss();
                }),
                Rc::new({
                    let pending = pending_join_rule.clone();
                    move || pending.set(None)
                }),
            )
        } else {
            Box(Modifier::new())
        };

    let mut content = screen_page(
        bar,
        Column(Modifier::new().fill_max_size()).child((
            screen_progress(
                busy || store.room_info_loading.get(),
                "space-settings:progress",
            ),
            Box(Modifier::new().fill_max_width().weight(1.0)).child(scrolling(
                &format!("space:settings:{space_id}"),
                rows(items),
            )),
        )),
        None,
    );
    let Some(action) = current.get() else {
        return stacked(
            stacked(content, join_rule_picker),
            crate::components::message_sheets::room_member_sheet(store.clone()),
        );
    };
    let run = |label,
               enabled,
               success_key,
               error_key,
               task: Box<dyn Fn(Arc<CoreClient>) -> JobFuture + Send + Sync>| {
        let (store, mutation, dialog) = (store.clone(), mutation.clone(), dialog.clone());
        let (success, error) = (action_success.clone(), action_error.clone());
        let task: Arc<dyn Fn(Arc<CoreClient>) -> JobFuture + Send + Sync> = task.into();
        button(l10n::text(label), enabled && !busy, move || {
            let task = task.clone();
            start_msg(
                &store,
                &mutation,
                &dialog,
                &success,
                &error,
                success_key,
                error_key,
                move |core| task(core),
            );
        })
    };
    let member_picker = |write: bool| {
        let mut rows = Vec::new();
        let mut sorted: Vec<&sages_core::MemberSummary> = members.iter().collect();
        sorted.sort_by(|a, b| sages_core::member_display_order(a, b));
        for member in sorted {
            let id = member.user_id.clone();
            let title = member.display_name.clone().unwrap_or_else(|| id.clone());
            let pic = avatar(
                &store,
                &title,
                member.avatar_url.as_deref(),
                Dp(40.0),
                theme().primary_container,
                theme().on_primary_container,
            );
            let powers = snapshot.as_ref().map(|info| &info.power_levels);
            let power = powers
                .map(|power| power.users.get(&id).copied().unwrap_or(power.users_default))
                .unwrap_or_default();
            let edit = (write && !member.is_me).then(|| {
                let (current, user, level) = (current.clone(), user.clone(), level.clone());
                let id = id.clone();
                Rc::new(move || {
                    user.set(id.clone());
                    level.set(power.to_string());
                    current.set(Some(Action::MemberRole));
                }) as Rc<dyn Fn()>
            });
            let open_member = (!write).then(|| {
                let (store, room) = (store.clone(), space_id.clone());
                let id = id.clone();
                let member_name = title.clone();
                let member_avatar = member.avatar_url.clone();
                let member_membership = member.membership.clone();
                Rc::new(move || {
                    store.select_room_member(
                        crate::components::message_sheets::RoomMemberTarget::new(
                            room.clone(),
                            id.clone(),
                            Some(member_name.clone()),
                            member_avatar.clone(),
                            member_membership.clone(),
                        ),
                    );
                }) as Rc<dyn Fn()>
            });
            rows.push(ListItem(
                title,
                Some(id),
                None,
                Some(pic),
                write.then(|| Text(power.to_string())),
                edit.or(open_member),
                None,
                Default::default(),
            ));
        }
        if let Some(Err(message)) = data.value() {
            let (data, store, room) = (data.clone(), store.clone(), space_id.clone());
            rows.push(error(message, move || load_data(&data, &store, &room)));
        }
        if data.pending() {
            rows.push(LinearProgressIndicator(
                None,
                LinearProgressIndicatorConfig {
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
            ));
        }
        dialog_rows("space:members", rows)
    };
    let room = space_id.clone();
    let blank = || Box(Modifier::new());
    let (title, body, confirm) = match action {
        Action::Details => {
            let next_name = name.get().trim().to_owned();
            let next_topic = topic.get().trim().to_owned();
            let next_alias = alias.get().trim().to_owned();
            let original = profile.cloned();
            let mut fields = Vec::new();
            if edit_name {
                fields.push(field("name", &name));
            }
            if edit_topic {
                fields.push(field("topic", &topic));
            }
            if manage {
                fields.push(field("address", &alias));
            }
            (
                "edit_details",
                Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(fields),
                run(
                    "save",
                    original.is_some() && (!edit_name || !next_name.is_empty()),
                    Some("space_details_updated"),
                    Some("could_not_update_the_space_try_again"),
                    Box::new(move |core| {
                        let (room, original, next_name, next_topic, next_alias) = (
                            room.clone(),
                            original.clone(),
                            next_name.clone(),
                            next_topic.clone(),
                            next_alias.clone(),
                        );
                        Box::pin(async move {
                            let Some(original) = original else {
                                return Ok(false);
                            };
                            if edit_name && original.name != next_name {
                                core.set_room_name(room.clone(), next_name).await?;
                            }
                            if edit_topic
                                && original.topic.as_deref().unwrap_or_default() != next_topic
                            {
                                core.set_room_topic(room.clone(), next_topic).await?;
                            }
                            if manage
                                && original.canonical_alias.as_deref().unwrap_or_default()
                                    != next_alias
                            {
                                core.set_room_canonical_alias(
                                    room,
                                    (!next_alias.is_empty()).then_some(next_alias),
                                    original.alt_aliases,
                                )
                                .await?;
                            }
                            Ok(false)
                        })
                    }),
                ),
            )
        }
        Action::RemovePhoto => (
            "profile_remove_photo",
            blank(),
            run(
                "remove",
                edit_photo,
                Some("avatar_updated"),
                Some("failed_to_update_avatar"),
                Box::new(move |core| {
                    let room = room.clone();
                    Box::pin(async move {
                        core.remove_room_avatar(room).await?;
                        Ok(false)
                    })
                }),
            ),
        ),
        Action::People => ("people", member_picker(false), blank()),
        Action::Roles => ("roles_and_permissions", member_picker(true), blank()),
        Action::Notifications => {
            let mut options = Vec::new();
            let shown_mode: Option<FfiRoomNotificationMode> =
                notification_mode_override.get().or_else(|| mode.cloned());
            for option in [
                FfiRoomNotificationMode::AllMessages,
                FfiRoomNotificationMode::MentionsAndKeywordsOnly,
                FfiRoomNotificationMode::Mute,
            ] {
                let (room, cascade) = (room.clone(), cascade_request.clone());
                let pending_mode = pending_notification_mode.clone();
                let scope =
                    notification_scopes(&store.settings.get().space_notification_scopes_json)
                        .get(&scope_key)
                        .cloned();
                let current_mode = mode.cloned();
                let click_store = store.clone();
                options.push(action_row(
                    l10n::text(mode_key(&option)),
                    None,
                    if shown_mode.as_ref().map(mode_key) == Some(mode_key(&option)) {
                        Symbols::check_circle
                    } else {
                        Symbols::circle
                    },
                    move || {
                        if cascade.pending() {
                            return;
                        }
                        let (room, option) = (room.clone(), option.clone());
                        pending_mode.set(Some(option.clone()));
                        let (scope, current_mode) = (scope.clone(), current_mode.clone());
                        cascade.start(&click_store, move |core| async move {
                            cascade_notification_mode(&core, &room, option, scope, current_mode)
                                .await
                        });
                    },
                ));
            }
            ("notifications", rows(options), blank())
        }
        Action::NewRoom => {
            let local_name = name.get().trim().to_owned();
            let local_topic = topic.get().trim().to_owned();
            let body = Column(Modifier::new().fill_max_width().gap(Dp(8.0)))
                .child((field("name", &name), field("topic", &topic)));
            (
                "new_room_in_this_space",
                body,
                run(
                    "create",
                    add_rooms && !local_name.is_empty(),
                    Some("room_added_to_space"),
                    Some("could_not_create_the_room_try_again"),
                    Box::new(move |core| {
                        let (room, name, topic) =
                            (room.clone(), local_name.clone(), local_topic.clone());
                        Box::pin(async move {
                            let created = core
                                .create_room(
                                    Some(name),
                                    (!topic.is_empty()).then_some(topic),
                                    Vec::new(),
                                    false,
                                    None,
                                )
                                .await?;
                            core.space_add_child(room, created, None, None).await?;
                            Ok(false)
                        })
                    }),
                ),
            )
        }
        Action::AddRooms => {
            let chosen = selected.get();
            let existing = children_request
                .value()
                .and_then(Result::ok)
                .map(|children| children.as_ref().clone())
                .unwrap_or_default();
            let candidates: Vec<_> = store
                .rooms
                .get()
                .iter()
                .filter(|candidate| {
                    !candidate.is_invited
                        && candidate.room_id != room
                        && !existing
                            .iter()
                            .any(|child| child.room_id == candidate.room_id)
                })
                .cloned()
                .collect();
            let mut choices = Vec::new();
            for candidate in candidates {
                let id = candidate.room_id;
                let checked = chosen.contains(&id);
                let selected = selected.clone();
                choices.push(action_row(
                    candidate.name,
                    None,
                    if checked {
                        Symbols::check_circle
                    } else {
                        Symbols::circle
                    },
                    move || {
                        selected.update(|rooms| {
                            if checked {
                                rooms.retain(|room| room != &id);
                            } else {
                                rooms.push(id.clone());
                            }
                        });
                    },
                ));
            }
            (
                "add_rooms",
                dialog_rows("space:choose-rooms", choices),
                run(
                    "add",
                    add_rooms && !chosen.is_empty(),
                    Some("room_added_to_space"),
                    Some("failed_to_add_room"),
                    Box::new(move |core| {
                        let (room, chosen) = (room.clone(), chosen.clone());
                        Box::pin(async move {
                            for child in chosen {
                                core.space_add_child(room.clone(), child, None, None)
                                    .await?;
                            }
                            Ok(false)
                        })
                    }),
                ),
            )
        }
        Action::Invite => {
            let id = user.get().trim().to_owned();
            (
                "invite_users",
                field("user_id", &user),
                run(
                    "invite",
                    invite_users && id.starts_with('@') && id.contains(':'),
                    Some("invitation_sent"),
                    Some("failed_to_invite_user"),
                    Box::new(move |core| {
                        let (room, id) = (room.clone(), id.clone());
                        Box::pin(async move {
                            core.invite_user(room, id).await?;
                            Ok(false)
                        })
                    }),
                ),
            )
        }
        Action::Leave => (
            "leave_space",
            Text(l10n::text("leave_rooms_warning")),
            run(
                "leave",
                true,
                None,
                Some("failed_to_leave_space"),
                Box::new(move |core| {
                    let room = room.clone();
                    Box::pin(async move {
                        core.leave_room(room).await?;
                        Ok(true)
                    })
                }),
            ),
        ),
        Action::MemberRole => {
            let member = user.get();
            let power = level.get().trim().parse::<i64>().ok();
            (
                "roles_and_permissions",
                field("power_level", &level),
                run(
                    "save",
                    manage && power.is_some(),
                    None,
                    Some("could_not_change_the_role_try_again"),
                    Box::new(move |core| {
                        let (room, member) = (room.clone(), member.clone());
                        Box::pin(async move {
                            if let Some(power) = power {
                                core.update_power_level_for_user(room, member, power)
                                    .await?;
                            }
                            Ok(false)
                        })
                    }),
                ),
            )
        }
    };
    content = stacked(
        stacked(
            stacked(content, form(dialog, l10n::text(title), body, confirm)),
            join_rule_picker,
        ),
        crate::components::message_sheets::room_member_sheet(store.clone()),
    );
    content
}

#[cfg(target_family = "wasm")]
type JobFuture = std::pin::Pin<Box<dyn Future<Output = Result<bool, FfiError>>>>;
#[cfg(not(target_family = "wasm"))]
type JobFuture = std::pin::Pin<Box<dyn Future<Output = Result<bool, FfiError>> + Send>>;

#[cfg(not(target_family = "wasm"))]
fn start(
    store: &Store,
    request: &Request<bool>,
    dialog: &DialogState,
    task: impl FnOnce(Arc<CoreClient>) -> JobFuture + Send + 'static,
) {
    if request.pending() {
        return;
    }
    request.start(store, task);
    dialog.dismiss();
}

#[cfg(target_family = "wasm")]
fn start(
    store: &Store,
    request: &Request<bool>,
    dialog: &DialogState,
    task: impl FnOnce(Arc<CoreClient>) -> JobFuture + Send + 'static,
) {
    if request.pending() {
        return;
    }
    request.start(store, task);
    dialog.dismiss();
}

#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
fn start_msg<F, Fut>(
    store: &Store,
    request: &Request<bool>,
    dialog: &DialogState,
    success: &Signal<Option<&'static str>>,
    error: &Signal<Option<&'static str>>,
    success_key: Option<&'static str>,
    error_key: Option<&'static str>,
    task: F,
) where
    F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<bool, FfiError>> + Send + 'static,
{
    if request.pending() {
        return;
    }
    success.set(success_key);
    error.set(error_key);
    request.start(store, task);
    dialog.dismiss();
}

#[cfg(target_family = "wasm")]
#[allow(clippy::too_many_arguments)]
fn start_msg<F, Fut>(
    store: &Store,
    request: &Request<bool>,
    dialog: &DialogState,
    success: &Signal<Option<&'static str>>,
    error: &Signal<Option<&'static str>>,
    success_key: Option<&'static str>,
    error_key: Option<&'static str>,
    task: F,
) where
    F: FnOnce(Arc<CoreClient>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<bool, FfiError>> + 'static,
{
    if request.pending() {
        return;
    }
    success.set(success_key);
    error.set(error_key);
    request.start(store, task);
    dialog.dismiss();
}

fn load_data(
    request: &Request<(Vec<MemberSummary>, Option<FfiRoomNotificationMode>)>,
    store: &Store,
    room: &str,
) {
    let room = room.to_owned();
    request.start(store, move |core| async move {
        let members = core.list_members(room.clone()).await?;
        let mode = core.room_notification_mode(room).await.ok().flatten();
        Ok((members, mode))
    });
}

fn load_children(request: &Request<Vec<SpaceChildInfo>>, store: &Store, space_id: &str) {
    let sid = space_id.to_owned();
    request.start(store, move |core| async move {
        let page = core.space_hierarchy(sid, None, 50, None, false).await?;
        Ok(page.children)
    });
}

fn reload(
    store: &Store,
    request: &Request<(Vec<MemberSummary>, Option<FfiRoomNotificationMode>)>,
    children: &Request<Vec<SpaceChildInfo>>,
    room: &str,
) {
    if !request.pending() {
        load_data(request, store, room);
    }
    if !children.pending() {
        load_children(children, store, room);
    }
    let _ = store.commands.send(Command::LoadRoomInfo {
        room_id: room.to_owned(),
    });
    let _ = store.commands.send(Command::LoadSpaces);
}

fn allowed(action: &ActionAvailability) -> bool {
    action.presentation == ActionPresentation::Enabled
}

fn section_title(title: String) -> View {
    Text(title)
        .size(theme().typography.title_small)
        .color(theme().primary)
        .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0))))
}

fn join_rule_name(rule: RoomJoinRule) -> &'static str {
    match rule {
        RoomJoinRule::Public => "Public",
        RoomJoinRule::Invite => "Invite",
        RoomJoinRule::Knock => "Knock",
        RoomJoinRule::Restricted => "Restricted",
        RoomJoinRule::KnockRestricted => "KnockRestricted",
    }
}

fn join_rule_label(rule: RoomJoinRule, long: bool) -> String {
    let key = match (rule, long) {
        (RoomJoinRule::Public, true) => "public_anyone_can_join",
        (RoomJoinRule::Public, false) => "anyone_can_join",
        (RoomJoinRule::Invite, _) => "invite_only",
        (RoomJoinRule::Knock, true) => "knock_ask_to_join",
        (RoomJoinRule::Knock, false) => "ask_to_join",
        (RoomJoinRule::Restricted, _) => "space_members_can_join",
        (RoomJoinRule::KnockRestricted, _) => "ask_to_join_with_space_members",
    };
    l10n::text(key)
}

fn pick_avatar(store: Rc<Store>, request: Rc<Request<bool>>, room: String) {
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
            request.start(&store, move |core| async move {
                #[cfg(not(target_family = "wasm"))]
                let bytes = tokio::task::spawn_blocking(move || std::fs::read(path))
                    .await
                    .map_err(|error| FfiError::Msg(error.to_string()))?
                    .map_err(FfiError::from)?;
                #[cfg(target_family = "wasm")]
                let bytes = std::fs::read(&path).map_err(FfiError::from)?;
                core.set_room_avatar(room, bytes, mime.to_owned()).await?;
                Ok(false)
            });
        },
    );
}

fn row(
    title: &str,
    detail: Option<String>,
    symbol: Symbol,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    ListItem(
        l10n::text(title),
        detail,
        None,
        Some(Icon(symbol).size(Sp(24.0)).color(theme().primary)),
        None,
        Some(Rc::new(click)),
        None,
        ListItemConfig {
            enabled,
            ..Default::default()
        },
    )
}

fn danger_row(title: &str, symbol: Symbol, enabled: bool, click: impl Fn() + 'static) -> View {
    let colors = ListItemColors {
        headline_color: theme().error,
        leading_icon_color: theme().error,
        ..Default::default()
    };
    ListItem(
        l10n::text(title),
        None,
        None,
        Some(Icon(symbol).size(Sp(24.0)).color(theme().error)),
        None,
        Some(Rc::new(click)),
        None,
        ListItemConfig {
            enabled,
            colors,
            ..Default::default()
        },
    )
}

fn dialog_rows(key: &str, children: Vec<View>) -> View {
    ScrollArea(
        Modifier::new().fill_max_width().max_height(Dp(320.0)),
        remember_scroll_state(key),
        rows(children),
    )
}

fn mode_key(mode: &FfiRoomNotificationMode) -> &'static str {
    match mode {
        FfiRoomNotificationMode::AllMessages => "all_messages",
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => "mentions_and_keywords_only",
        FfiRoomNotificationMode::Mute => "mute",
    }
}

fn mode_display_key(mode: &FfiRoomNotificationMode) -> &'static str {
    match mode {
        FfiRoomNotificationMode::AllMessages => "all_messages",
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => "mentions_only",
        FfiRoomNotificationMode::Mute => "muted",
    }
}
