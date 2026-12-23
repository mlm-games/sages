use std::rc::Rc;

use repose_core::{FontWeight, PaddingValues, prelude::*};
use repose_material::{Icon, material3::*};
use repose_ui::{
    scroll::{ScrollArea, remember_scroll_state},
    *,
};
use sages_core::SpaceSection;

use super::layout::*;
use crate::{
    components::{
        avatar::{avatar, shaped_avatar},
        chat_sheets::create_room_sheet,
        core::icon_button,
    },
    l10n,
    request::Request,
    store::{Command, Route, Store},
    symbols::Symbols,
    theme,
};

pub fn space_detail_screen(store: Rc<Store>, space_id: String, name: String) -> View {
    let sections = remember_with_key(
        format!("space:sections:{space_id}"),
        Request::<Vec<SpaceSection>>::new,
    );
    let sections_sheet = remember_with_key(format!("space:sections-sheet:{space_id}"), || {
        SheetState::new(Dp(320.0))
    });
    let section_editor =
        remember_with_key(format!("space:edit-section:{space_id}"), DialogState::new);
    let section_name = remember_with_key(format!("space:section-name:{space_id}"), || {
        signal(String::new())
    });
    let section_tag = remember_with_key(format!("space:section-tag:{space_id}"), || {
        signal(None::<String>)
    });
    let move_state = remember_with_key(format!("space:move-child:{space_id}"), DialogState::new);
    let move_room = remember_with_key(format!("space:move-room-id:{space_id}"), || {
        signal(String::new())
    });
    let update = remember_with_key(
        format!("space:section-update:{space_id}"),
        Request::<bool>::new,
    );
    let action_success = remember_with_key(format!("space:action-success:{space_id}"), || {
        signal(None::<(&'static str, String)>)
    });
    let action_error = remember_with_key(format!("space:action-error:{space_id}"), || {
        signal(None::<&'static str>)
    });
    if sections.value().is_none() && !sections.pending() {
        reload_sections(&sections, &store);
    }
    if let Some(outcome) = update.take() {
        match outcome {
            Ok(refresh_children) => {
                if let Some((key, arg)) = action_success.get() {
                    action_success.set(None);
                    crate::app::show_snackbar(if arg.is_empty() {
                        l10n::text(key)
                    } else {
                        l10n::text_with(key, &[&arg])
                    });
                }
                reload_sections(&sections, &store);
                if *refresh_children {
                    refresh_hierarchy(&store, &space_id);
                }
            }
            Err(error) => {
                let shown = crate::components::core::user_message(&error, action_error.get());
                action_success.set(None);
                action_error.set(None);
                crate::app::show_snackbar(shown);
            }
        }
    }
    let known = sections.value().and_then(Result::ok).unwrap_or_default();
    let members_data = remember_with_key(
        format!("space:members:{space_id}"),
        Request::<Vec<sages_core::MemberSummary>>::new,
    );
    if members_data.value().is_none() && !members_data.pending() {
        let room = space_id.clone();
        members_data.start(
            &store,
            move |core| async move { core.list_members(room).await },
        );
    }
    let members = members_data
        .value()
        .and_then(Result::ok)
        .map(|list| (*list).clone())
        .unwrap_or_default();
    let action_state = remember_with_key(
        format!("space:actions:{space_id}"),
        Request::<sages_core::RoomActionState>::new,
    );
    if action_state.value().is_none() && !action_state.pending() {
        let room = space_id.clone();
        action_state.start(&store, move |core| async move {
            core.room_action_state(room).await
        });
    }
    let (can_manage_children, space_child_reason, can_invite, invite_reason) =
        match action_state.value().and_then(Result::ok) {
            Some(state) => (
                state.space_child.presentation == sages_core::ActionPresentation::Enabled,
                state.space_child.reason.clone(),
                state.invite.presentation == sages_core::ActionPresentation::Enabled,
                state.invite.reason.clone(),
            ),
            None => (false, None, false, None),
        };
    let children = store.space_children.get();
    let is_loading = store.space_hierarchy_loading.get();
    let add_request =
        remember_with_key(format!("space:add-request:{space_id}"), Request::<()>::new);
    if let Some(result) = add_request.take() {
        match result {
            Ok(_) => {
                if let Some((key, arg)) = action_success.get() {
                    action_success.set(None);
                    crate::app::show_snackbar(if arg.is_empty() {
                        l10n::text(key)
                    } else {
                        l10n::text_with(key, &[&arg])
                    });
                }
                refresh_hierarchy(&store, &space_id);
            }
            Err(error) => {
                let shown = crate::components::core::user_message(&error, action_error.get());
                action_success.set(None);
                action_error.set(None);
                crate::app::show_snackbar(shown);
            }
        }
    }
    let reload = store.clone();
    let id = space_id.clone();
    let settings = store.clone();
    let settings_id = space_id.clone();
    let add_sheet = remember_with_key(format!("space:add-sheet:{space_id}"), || {
        SheetState::new(Dp(320.0))
    });
    let create_room_sheet_state =
        remember_with_key(format!("space:create-room:{space_id}"), SheetState::modal);
    let invite_state = remember_with_key(format!("space:invite:{space_id}"), DialogState::new);
    let invite_user_id = remember_with_key(format!("space:invite-user:{space_id}"), || {
        signal(String::new())
    });
    let invite_suggestions = remember_with_key(
        format!("space:invite-suggestions:{space_id}"),
        Request::<Vec<sages_core::DirectoryUser>>::new,
    );
    let invite_suggestion_list =
        remember_with_key(format!("space:invite-suggestions-list:{space_id}"), || {
            std::cell::RefCell::new(Vec::<sages_core::DirectoryUser>::new())
        });
    let invite_last_query =
        remember_with_key(format!("space:invite-last-query:{space_id}"), || {
            std::cell::RefCell::new(String::new())
        });
    let invite_save = remember_with_key(
        format!("space:invite-save:{space_id}"),
        Request::<bool>::new,
    );
    if let Some(result) = invite_save.take() {
        match result {
            Ok(_) => {
                if let Some((key, _arg)) = action_success.get() {
                    action_success.set(None);
                    crate::app::show_snackbar(l10n::text(key));
                }
            }
            Err(error) => {
                let shown = crate::components::core::user_message(&error, action_error.get());
                action_success.set(None);
                action_error.set(None);
                crate::app::show_snackbar(shown);
            }
        }
    }

    let add_state = remember_with_key(format!("space:add:{space_id}"), DialogState::new);
    let add_id = remember_with_key(format!("space:add-id:{space_id}"), || signal(String::new()));
    let add_suggested =
        remember_with_key(format!("space:add-suggested:{space_id}"), || signal(false));
    let parent = store
        .spaces
        .get()
        .into_iter()
        .find(|space| space.room_id == space_id);
    let title = parent
        .as_ref()
        .map(|space| space.name.clone())
        .unwrap_or(name);
    let back = store.clone();
    let bar = TopAppBar(
        Text(title)
            .type_style(theme().typography.title_medium)
            .font_weight(FontWeight::SEMI_BOLD)
            .max_lines(1)
            .overflow_ellipsize(),
        None,
        Some(icon_button(Symbols::arrow_back, move || back.pop_route())),
        vec![
            IconButton(
                Icon(Symbols::refresh).size(Sp(24.0)),
                {
                    let sections = sections.clone();
                    move || {
                        refresh_hierarchy(&reload, &id);
                        if !sections.pending() {
                            reload_sections(&sections, &reload);
                        }
                    }
                },
                IconButtonConfig {
                    enabled: !is_loading,
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("refresh"))),
            icon_button(Symbols::tune, {
                let sheet = sections_sheet.clone();
                move || sheet.show()
            })
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("sections"))),
            icon_button(Symbols::settings, move || {
                settings.push_route(Route::SpaceSettings {
                    space_id: settings_id.clone(),
                })
            })
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("settings"))),
        ],
        TopAppBarConfig {
            colors: screen_app_bar_colors(),
            ..Default::default()
        },
    );

    let header = parent.map(|space| {
        let pic = avatar(
            &store,
            &space.name,
            space.avatar_url.as_deref(),
            Dp(56.0),
            theme().primary_container,
            theme().on_primary_container,
        );
        Box(Modifier::new().fill_max_width().padding(Dp(16.0))).child(Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width(),
                color: theme().surface_container_low,
                shape_radius: Dp(12.0),
                ..Default::default()
            },
            move || {
                let mut name_row: Vec<View> = vec![
                    Text(space.name.clone())
                        .type_style(theme().typography.title_large)
                        .font_weight(FontWeight::BOLD),
                ];
                if space.is_public {
                    name_row.push(
                        Box(Modifier::new()
                            .background(theme().secondary_container)
                            .clip_rounded(theme().shapes.small)
                            .padding_values(PaddingValues {
                                left: Dp(8.0),
                                right: Dp(8.0),
                                top: Dp(2.0),
                                bottom: Dp(2.0),
                            }))
                        .child(
                            Text(l10n::text("public")).type_style(theme().typography.label_small),
                        ),
                    );
                }
                let identity = Row(Modifier::new()
                    .fill_max_width()
                    .gap(Dp(16.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    pic.clone(),
                    Column(Modifier::new().weight(1.0)).child((
                        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER))
                            .with_children(name_row),
                        Text(l10n::text_with(
                            "members",
                            &[&space.member_count.to_string()],
                        ))
                        .type_style(theme().typography.body_medium)
                        .color(theme().on_surface_variant),
                    )),
                ));
                let mut content = Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding(Dp(16.0))
                        .gap(Dp(12.0)),
                )
                .child(identity);
                if let Some(html) = space
                    .topic_html
                    .as_ref()
                    .filter(|html| !html.trim().is_empty())
                {
                    content = content.child(
                        AnnotatedText(crate::components::formatted_body::parse_formatted_body(
                            &crate::components::message::body_request(
                                html,
                                theme().surface,
                                theme().on_surface_variant,
                            ),
                        ))
                        .type_style(theme().typography.body_medium)
                        .color(theme().on_surface_variant),
                    );
                } else if let Some(topic) = space
                    .topic
                    .as_ref()
                    .filter(|topic| !topic.trim().is_empty())
                {
                    content = content.child(
                        Text(topic.clone())
                            .type_style(theme().typography.body_medium)
                            .color(theme().on_surface_variant),
                    );
                }
                content
            },
        ))
    });
    let mut items = Vec::new();
    let mut groups: Vec<(Option<String>, Vec<_>)> = Vec::new();
    for child in &children {
        let tag = child.section_tag.clone();
        if let Some((_, list)) = groups.iter_mut().find(|(t, _)| *t == tag) {
            list.push(child.clone());
        } else {
            groups.push((tag, vec![child.clone()]));
        }
    }
    for known_section in known
        .iter()
        .filter(|section| section.space_id.as_deref() == Some(&space_id))
    {
        if !groups
            .iter()
            .any(|(tag, _)| tag.as_ref() == Some(&known_section.tag))
        {
            groups.push((Some(known_section.tag.clone()), Vec::new()));
        }
    }
    groups.sort_by_key(|(tag, _)| match tag {
        None => 0,
        Some(tag) => known
            .iter()
            .position(|section| &section.tag == tag)
            .map_or(usize::MAX, |index| index + 1),
    });
    if groups.is_empty() && !is_loading {
        items.push(crate::components::core::empty_state(
            Icon(Symbols::folder_open)
                .size(Sp(64.0))
                .color(theme().on_surface_variant.with_alpha_f32(0.6)),
            l10n::text("this_space_is_empty"),
            Some(l10n::text(
                "add_rooms_or_subspaces_to_organize_your_conversations",
            )),
            None,
        ));
    }
    for (tag, list) in groups {
        let title = tag
            .as_ref()
            .and_then(|tag| known.iter().find(|section| &section.tag == tag))
            .map(|section| section.name.clone())
            .unwrap_or_else(|| l10n::text("rooms_and_spaces"));
        let section_count = list.len();
        items.push(crate::components::core::section_header(
            title,
            Some(section_count),
            None,
        ));
        let mut subspaces: Vec<sages_core::SpaceChildInfo> = Vec::new();
        let mut rooms_only: Vec<sages_core::SpaceChildInfo> = Vec::new();
        for child in list {
            if child.is_space {
                subspaces.push(child);
            } else {
                rooms_only.push(child);
            }
        }
        let show_rooms_header = !subspaces.is_empty() && !rooms_only.is_empty();
        let rooms_count = rooms_only.len();
        let room_start = subspaces.len();
        let mut all_children = subspaces;
        all_children.extend(rooms_only);
        for (child_index, child) in all_children.into_iter().enumerate() {
            if show_rooms_header && child_index == room_start {
                items.push(crate::components::core::section_header(
                    l10n::text("rooms"),
                    Some(rooms_count),
                    None,
                ));
            }
            let child_id = child.room_id;
            let child_name = child
                .name
                .or(child.alias)
                .unwrap_or_else(|| child_id.clone());
            let topic = child.topic;
            let avatar_url = child.avatar_url;
            let is_space = child.is_space;
            let nav = store.clone();
            let current = space_id.clone();
            let unread = store
                .rooms
                .get()
                .iter()
                .find(|room| room.room_id == child_id)
                .map(|room| (room.messages, room.notifications, room.marked_unread));
            let has_unread = unread.is_some_and(|(messages, notifications, marked)| {
                messages > 0 || notifications > 0 || marked
            });
            let pic = shaped_avatar(
                &store,
                &child_name,
                avatar_url.as_deref(),
                Dp(40.0),
                theme().shapes.small,
                theme().primary_container,
                theme().on_primary_container,
            );
            let pic = match unread.filter(|_| has_unread) {
                Some((messages, notifications, marked)) => {
                    let th = theme();
                    let highlighted = notifications > 0 || marked;
                    let count = if notifications > 0 {
                        notifications
                    } else if marked {
                        messages.max(1)
                    } else {
                        messages
                    };
                    let show_count = highlighted || store.settings.get().show_silent_unread_count;
                    let cap = crate::theme::limits::UNREAD_BADGE_CAP;
                    let text = if !show_count {
                        "•".to_string()
                    } else if count > cap {
                        format!("{cap}+")
                    } else {
                        count.to_string()
                    };
                    let badge = TextBadge(
                        text,
                        if highlighted {
                            BadgeConfig::default()
                        } else {
                            BadgeConfig {
                                container_color: th.surface_variant,
                                content_color: th.on_surface_variant,
                                ..Default::default()
                            }
                        },
                    );
                    ZStack(Modifier::new()).child((
                        pic,
                        Box(Modifier::new().absolute().inset(
                            None,
                            Some(Dp(-4.0)),
                            Some(Dp(-4.0)),
                            None,
                        ))
                        .child(badge),
                    ))
                }
                None => pic,
            };
            let move_target = child_id.clone();
            let move_room = move_room.clone();
            let move_state = move_state.clone();
            let more = icon_button(Symbols::more_vert, move || {
                move_room.set(move_target.clone());
                move_state.show();
            })
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("move_to_section")));
            let trailing = Row(Modifier::new().align_items(AlignItems::CENTER)).child((
                Text(child.member_count.to_string())
                    .type_style(theme().typography.label_medium)
                    .color(theme().on_surface_variant),
                more,
            ));
            let row_topic = topic;
            let mut text_lines: Vec<View> = vec![
                Text(child_name.clone())
                    .type_style(theme().typography.body_large)
                    .color(theme().on_surface)
                    .font_weight(if has_unread {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .max_lines(1)
                    .overflow_ellipsize(),
            ];
            if let Some(topic_text) = &row_topic {
                text_lines.push(
                    Text(topic_text.clone())
                        .type_style(theme().typography.body_medium)
                        .color(theme().on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize(),
                );
            }
            let (row_min_h, row_v_pad) = if row_topic.is_some() {
                (Dp(72.0), Dp(8.0))
            } else {
                (Dp(56.0), Dp(8.0))
            };
            items.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .min_height(row_min_h)
                    .padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: row_v_pad,
                        bottom: row_v_pad,
                    })
                    .align_items(AlignItems::CENTER)
                    .indication(repose_material::ripple::ripple(
                        repose_material::ripple::RippleConfig::default(),
                    ))
                    .clickable()
                    .on_click({
                        let nav = nav.clone();
                        let current = current.clone();
                        move || {
                            if child_id == current {
                                return;
                            }
                            if !matches!(
                                child.membership,
                                Some(sages_core::RoomListMembership::Joined)
                            ) {
                                nav.push_route(Route::JoinRoom(
                                    crate::matrix_links::RoomLink::room(child_id.clone()),
                                ));
                            } else if is_space {
                                nav.push_route(Route::SpaceDetail {
                                    space_id: child_id.clone(),
                                    name: child_name.clone(),
                                });
                            } else {
                                nav.open_room(&child_id, None);
                            }
                        }
                    }))
                .child((
                    Box(Modifier::new().padding_values(PaddingValues {
                        right: Dp(12.0),
                        ..Default::default()
                    }))
                    .child(pic.clone()),
                    Column(
                        Modifier::new()
                            .weight(1.0)
                            .justify_content(JustifyContent::CENTER),
                    )
                    .with_children(text_lines),
                    Box(Modifier::new().padding_values(PaddingValues {
                        left: Dp(12.0),
                        ..Default::default()
                    }))
                    .child(trailing),
                )),
            );
        }
    }
    if let Some(next) = store.space_hierarchy_next.get() {
        let store = store.clone();
        let space = space_id.clone();
        items.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(OutlinedButton(
                Modifier::new(),
                move || {
                    store.load_space_hierarchy(&space, Some(next.clone()));
                },
                ButtonConfig {
                    enabled: !is_loading,
                    ..Default::default()
                },
                move || {
                    let mut content: Vec<View> = Vec::new();
                    if is_loading {
                        content.push(LoadingIndicator(
                            None,
                            LoadingIndicatorConfig {
                                modifier: Modifier::new().size(Dp(16.0), Dp(16.0)),
                                ..Default::default()
                            },
                        ));
                        content.push(Space(Modifier::new().width(Dp(8.0))));
                    }
                    content.push(Text(l10n::text(if is_loading {
                        "loading"
                    } else {
                        "load_more"
                    })));
                    Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(content)
                },
            )),
        );
    }
    let add_open = add_sheet.clone();
    let add = ExtendedFAB(
        Some(Icon(Symbols::add)),
        l10n::text("add"),
        move || add_open.show(),
        FABConfig::default(),
    );
    let content = if items.is_empty() && is_loading {
        loading()
    } else {
        scrolling(&format!("space:detail:{space_id}"), rows(items))
    };
    let body = Column(Modifier::new().fill_max_size()).with_children(
        header
            .into_iter()
            .chain(std::iter::once(
                Box(Modifier::new().fill_max_width().weight(1.0)).child(content),
            ))
            .collect(),
    );
    let add_sheet_view = {
        let create = create_room_sheet_state.clone();
        let add_dialog = add_state.clone();
        let invite = invite_state.clone();
        let dismiss = add_sheet.clone();
        ModalBottomSheet(
            add_sheet.clone(),
            Modifier::new(),
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        left: theme::spacing::LG,
                        right: theme::spacing::LG,
                        ..Default::default()
                    })
                    .gap(theme::spacing::XS),
            )
            .child((
                Text(l10n::text("actions"))
                    .type_style(theme().typography.title_large)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        top: theme::spacing::SM,
                        bottom: theme::spacing::SM,
                        ..Default::default()
                    })),
                add_action_item(
                    Symbols::add_comment,
                    "new_room_in_this_space",
                    if can_manage_children {
                        Some(l10n::text("create_a_room_inside_this_space"))
                    } else {
                        space_child_reason.clone()
                    },
                    can_manage_children,
                    {
                        let create = create.clone();
                        let dismiss = dismiss.clone();
                        move || {
                            dismiss.dismiss();
                            create.show()
                        }
                    },
                ),
                add_action_item(
                    Symbols::add,
                    "add_rooms",
                    if can_manage_children {
                        Some(l10n::text("add_existing_rooms_to_this_space"))
                    } else {
                        space_child_reason.clone()
                    },
                    can_manage_children,
                    {
                        let dismiss = dismiss.clone();
                        move || {
                            dismiss.dismiss();
                            add_dialog.show()
                        }
                    },
                ),
                add_action_item(
                    Symbols::person_add,
                    "invite_users",
                    if can_invite {
                        Some(l10n::text("invite_users_to_this_space"))
                    } else {
                        invite_reason.clone()
                    },
                    can_invite,
                    {
                        let dismiss = dismiss.clone();
                        move || {
                            dismiss.dismiss();
                            invite.show()
                        }
                    },
                ),
                Space(Modifier::new().height(theme::spacing::XXL)),
            )),
            Default::default(),
        )
    };
    let frame = Scaffold(
        move |padding| screen_content(padding, false, body.clone()),
        ScaffoldConfig {
            top_bar: Some(bar),
            floating_action_button: (can_manage_children || can_invite).then_some(add),
            container_color: theme().surface_container,
            content_color: theme().on_surface,
            ..Default::default()
        },
    );

    let target = add_id.get();
    let suggested_now = add_suggested.get();
    let existing_ids: std::collections::HashSet<String> = store
        .space_children
        .get()
        .iter()
        .map(|child| child.room_id.clone())
        .collect();
    let available: Vec<(String, String)> = store
        .rooms
        .get()
        .iter()
        .filter(|room| {
            !room.is_invited && !existing_ids.contains(&room.room_id) && room.room_id != space_id
        })
        .map(|room| (room.room_id.clone(), room.name.clone()))
        .collect();
    let confirm = {
        let st = store.clone();
        let value = target.clone();
        let sid = space_id.clone();
        let state = add_state.clone();
        let suggested = add_suggested.clone();
        let (success, error) = (action_success.clone(), action_error.clone());
        button(
            l10n::text("add"),
            !value.trim().is_empty() && !add_request.pending(),
            move || {
                let (sid, v) = (sid.clone(), value.trim().to_owned());
                let is_suggested = suggested.get();
                success.set(Some(("room_added_to_space", String::new())));
                error.set(Some("failed_to_add_room"));
                add_request.start(&st, move |core| async move {
                    core.space_add_child(sid, v, None, Some(is_suggested)).await
                });
                state.dismiss();
            },
        )
    };
    let body = if available.is_empty() {
        Text(l10n::text("all_your_rooms_are_already_in_this_space"))
            .type_style(theme().typography.body_medium)
            .color(theme().on_surface_variant)
    } else {
        let mut rows: Vec<View> = Vec::new();
        for (room_id, room_name) in &available {
            let room_id = room_id.clone();
            let picked = add_id.clone();
            let picked_row = add_id.clone();
            let value = room_id.clone();
            let row_value = room_id.clone();
            let is_selected = target == *room_id;
            rows.push(ListItem(
                room_name.clone(),
                Some(room_id.clone()),
                None,
                Some(RadioButton(
                    is_selected,
                    move || picked.set(value.clone()),
                    Default::default(),
                )),
                None,
                Some(Rc::new(move || picked_row.set(row_value.clone()))),
                None,
                ListItemConfig {
                    supporting_max_lines: Some(1),
                    supporting_ellipsis: true,
                    ..Default::default()
                },
            ));
        }
        let suggested_row = add_suggested.clone();
        Column(Modifier::new().fill_max_width()).child((
            ScrollArea(
                Modifier::new().fill_max_width().max_height(Dp(300.0)),
                remember_scroll_state(format!("space:add-scroll:{space_id}")),
                Column(Modifier::new().fill_max_width().gap(Dp(4.0))).with_children(rows),
            ),
            Box(Modifier::new().height(Dp(12.0))),
            Row(Modifier::new().align_items(AlignItems::CENTER)).child((
                Checkbox(
                    suggested_now,
                    move |value| suggested_row.set(value),
                    Default::default(),
                ),
                Box(Modifier::new().width(Dp(8.0))),
                Text(l10n::text("mark_as_suggested")),
            )),
        ))
    };
    let mut options = vec![button(l10n::text("new_section"), !update.pending(), {
        let (name, tag, editor) = (
            section_name.clone(),
            section_tag.clone(),
            section_editor.clone(),
        );
        move || {
            name.set(String::new());
            tag.set(None);
            editor.show();
        }
    })];
    if let Some(Err(message)) = sections.value() {
        let sections = sections.clone();
        let store = store.clone();
        options.push(error(message, move || reload_sections(&sections, &store)));
    }
    let delete_state =
        remember_with_key(format!("space:delete-section:{space_id}"), DialogState::new);
    let delete_target = remember_with_key(format!("space:delete-target:{space_id}"), || {
        signal(None::<SpaceSection>)
    });
    for (index, entry) in known.iter().enumerate() {
        let rename: Rc<dyn Fn()> = Rc::new({
            let (name, tag, editor) = (
                section_name.clone(),
                section_tag.clone(),
                section_editor.clone(),
            );
            let entry = entry.clone();
            move || {
                name.set(entry.name.clone());
                tag.set(Some(entry.tag.clone()));
                editor.show();
            }
        });
        let saving = update.pending();
        let (target, dialog) = (delete_target.clone(), delete_state.clone());
        let delete_entry = entry.clone();
        let actions = vec![
            reorder_button(
                &store,
                &update,
                &action_success,
                &action_error,
                &entry.tag,
                index.saturating_sub(1),
                Symbols::expand_less,
                !saving && index > 0,
                "move_section_up",
            ),
            reorder_button(
                &store,
                &update,
                &action_success,
                &action_error,
                &entry.tag,
                index + 1,
                Symbols::expand_more,
                !saving && index + 1 < known.len(),
                "move_section_down",
            ),
            IconButton(
                Icon(Symbols::edit).size(Sp(24.0)),
                {
                    let rename = rename.clone();
                    move || rename()
                },
                IconButtonConfig {
                    enabled: !saving,
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("rename_section"))),
            IconButton(
                Icon(Symbols::delete).size(Sp(24.0)).color(theme().error),
                move || {
                    target.set(Some(delete_entry.clone()));
                    dialog.show();
                },
                IconButtonConfig {
                    enabled: !saving,
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("delete_section"))),
        ];
        let section_count = children
            .iter()
            .filter(|child| child.section_tag.as_ref() == Some(&entry.tag))
            .count();
        options.push(ListItem(
            entry.name.clone(),
            Some(l10n::text_with(
                "rooms_in_count_n",
                &[&section_count.to_string()],
            )),
            None,
            None,
            Some(
                Row(Modifier::new()
                    .gap(theme::spacing::XS)
                    .align_items(AlignItems::CENTER))
                .with_children(actions),
            ),
            Some(rename),
            None,
            ListItemConfig {
                enabled: !saving,
                ..Default::default()
            },
        ));
    }
    let sheet_title = Text(l10n::text("sections"))
        .type_style(theme().typography.title_large)
        .modifier(Modifier::new().padding_values(PaddingValues {
            top: theme::spacing::SM,
            bottom: theme::spacing::SM,
            ..Default::default()
        }));
    let sheet = ModalBottomSheet(
        sections_sheet,
        Modifier::new(),
        Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    left: theme::spacing::LG,
                    right: theme::spacing::LG,
                    ..Default::default()
                })
                .gap(theme::spacing::XS),
        )
        .child((
            sheet_title,
            ScrollArea(
                Modifier::new().fill_max_width().max_height(Dp(320.0)),
                repose_ui::scroll::remember_scroll_state(&format!(
                    "space:section-scroll:{space_id}"
                )),
                rows(options),
            ),
            Space(Modifier::new().height(theme::spacing::XXL)),
        )),
        Default::default(),
    );
    let name = section_name.get();
    let tag = section_tag.get();
    let editor_title = l10n::text(if tag.is_some() {
        "rename_section"
    } else {
        "new_section"
    });
    let save = button(
        l10n::text("save"),
        !name.trim().is_empty() && !update.pending(),
        {
            let (store, update, editor) = (store.clone(), update.clone(), section_editor.clone());
            let (name, space) = (name.trim().to_owned(), space_id.clone());
            let (success, error) = (action_success.clone(), action_error.clone());
            move || {
                let (name, tag, space) = (name.clone(), tag.clone(), space.clone());
                if tag.is_some() {
                    success.set(Some(("section_renamed_to_named", name.clone())));
                    error.set(Some("failed_to_save_section"));
                } else {
                    success.set(Some(("section_created_named", name.clone())));
                    error.set(Some("failed_to_create_section"));
                }
                update.start(&store, move |core| async move {
                    match tag {
                        Some(tag) => core.rename_section(tag, name).await?,
                        None => {
                            core.create_section(name, space).await?;
                        }
                    }
                    Ok(false)
                });
                editor.dismiss();
            }
        },
    );
    let editor = form(
        section_editor,
        editor_title,
        field("section_name", &section_name),
        save,
    );
    let invite_value = invite_user_id.get();
    if let Some(Ok(list)) = invite_suggestions.take() {
        *invite_suggestion_list.borrow_mut() = (*list).clone();
    }
    if invite_value != *invite_last_query.borrow() {
        *invite_last_query.borrow_mut() = invite_value.clone();
        if invite_value.starts_with('@') && invite_value.len() > 1 {
            let term = invite_value.clone();
            invite_suggestions.start(
                &store,
                |core| async move { core.search_users(term, 10).await },
            );
        } else if invite_value.trim().is_empty() {
            invite_suggestion_list.borrow_mut().clear();
        }
    }
    let invite_valid = invite_value.starts_with('@') && invite_value.contains(':');
    let invite_confirm = {
        let st = store.clone();
        let sid = space_id.clone();
        let user = invite_value.trim().to_owned();
        let dialog = invite_state.clone();
        let save = invite_save.clone();
        let save_label = invite_save.clone();
        let (success, error) = (action_success.clone(), action_error.clone());
        Button(
            Modifier::new(),
            move || {
                let (sid, user) = (sid.clone(), user.clone());
                success.set(Some(("invitation_sent", String::new())));
                error.set(Some("failed_to_invite_user"));
                save.start(&st, move |core| async move {
                    core.invite_user(sid, user).await?;
                    Ok(true)
                });
                dialog.dismiss();
            },
            ButtonConfig {
                enabled: invite_valid && !invite_save.pending(),
                ..Default::default()
            },
            move || {
                let invite_save = save_label.clone();
                if invite_save.pending() {
                    Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                        CircularWavyProgressIndicator(
                            None,
                            CircularWavyProgressIndicatorConfig {
                                size: Dp(16.0),
                                ..Default::default()
                            },
                        ),
                        Text(l10n::text("invite")),
                    ))
                } else {
                    Text(l10n::text("invite"))
                }
            },
        )
    };
    let invite_body = {
        let mut children: Vec<View> = vec![OutlinedTextField(
            Modifier::new().fill_max_width(),
            invite_value.clone(),
            {
                let f = invite_user_id.clone();
                move |v| f.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("user_id")),
                placeholder: Some(l10n::text("user_id_placeholder")),
                single_line: true,
                is_error: !invite_value.trim().is_empty() && !invite_valid,
                enabled: !invite_save.pending(),
                ..Default::default()
            },
        )];
        let local_matches: Vec<sages_core::DirectoryUser> = members
            .iter()
            .filter(|member| {
                let needle = invite_value.trim().to_lowercase();
                needle.is_empty()
                    || member.user_id.to_lowercase().contains(&needle)
                    || member
                        .display_name
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase().contains(&needle))
            })
            .take(10)
            .map(|member| sages_core::DirectoryUser {
                user_id: member.user_id.clone(),
                display_name: member.display_name.clone(),
                avatar_url: member.avatar_url.clone(),
            })
            .collect();
        let directory_matches = invite_suggestion_list.borrow().clone();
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
                let picked = invite_user_id.clone();
                let user_id = user.user_id.clone();
                let display = user
                    .display_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| user.user_id.clone());
                suggestion_rows.push(ListItem(
                    display,
                    Some(user.user_id.clone()),
                    None,
                    Some(avatar(
                        &store,
                        &user_id,
                        user.avatar_url.as_deref(),
                        Dp(40.0),
                        theme().primary_container,
                        theme().on_primary_container,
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
        push_group(l10n::text("space_members_of_any"), local_matches);
        push_group(l10n::text("people_on_your_server"), directory_matches);
        if !suggestion_rows.is_empty() {
            children.push(Box(Modifier::new().height(Dp(4.0))));
            children.extend(suggestion_rows);
        }
        Column(Modifier::new().fill_max_width().gap(Dp(4.0))).with_children(children)
    };
    let mut overlays = vec![
        sheet,
        editor,
        add_sheet_view,
        create_room_sheet(
            store.clone(),
            create_room_sheet_state,
            Some(space_id.clone()),
        ),
        form(
            invite_state,
            l10n::text("invite_user_to_space"),
            invite_body,
            invite_confirm,
        ),
        form(add_state, l10n::text("add_room_to_space"), body, confirm),
    ];
    if let Some(target) = delete_target.get() {
        let remove = {
            let (store, update, dialog) = (store.clone(), update.clone(), delete_state.clone());
            let (success, error) = (action_success.clone(), action_error.clone());
            let tag = target.tag;
            button(l10n::text("delete_section"), !update.pending(), move || {
                let tag = tag.clone();
                success.set(Some(("section_deleted", String::new())));
                error.set(Some("failed_to_delete_section"));
                update.start(&store, move |core| async move {
                    core.delete_section(tag).await?;
                    Ok(true)
                });
                dialog.dismiss();
            })
        };
        overlays.push(form(
            delete_state,
            l10n::text("delete_section"),
            Text(l10n::text_with(
                "delete_section_warning_named",
                &[&target.name],
            )),
            remove,
        ));
    }
    let mut choices = Vec::new();
    for (title, tag) in std::iter::once((l10n::text("rooms_and_spaces"), None)).chain(
        known
            .iter()
            .map(|entry| (entry.name.clone(), Some(entry.tag.clone()))),
    ) {
        let (store, update, move_state) = (store.clone(), update.clone(), move_state.clone());
        let (success, error) = (action_success.clone(), action_error.clone());
        let room = move_room.get();
        choices.push(button(title, !update.pending(), move || {
            let (room, tag) = (room.clone(), tag.clone());
            success.set(Some((
                if tag.is_some() {
                    "moved_into_section"
                } else {
                    "moved_out_of_a_section"
                },
                String::new(),
            )));
            error.set(Some("failed_to_move_into_section"));
            update.start(&store, move |core| async move {
                core.set_room_section(room, tag).await?;
                Ok(true)
            });
            move_state.dismiss();
        }));
    }
    overlays.push(form(
        move_state,
        l10n::text("move_to_section"),
        rows(choices),
        Box(Modifier::new()),
    ));
    stacked(
        frame,
        ZStack(Modifier::new().fill_max_size()).with_children(overlays),
    )
}

fn add_action_item(
    icon: repose_material::Symbol,
    title: &str,
    description: Option<String>,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    let th = theme();
    let tile = Surface(
        SurfaceConfig {
            modifier: Modifier::new().size(Dp(40.0), Dp(40.0)),
            shape_radius: th.shapes.small,
            color: th.secondary_container,
            ..Default::default()
        },
        move || {
            Center(Modifier::new().fill_max_size())
                .child(Icon(icon).size(Sp(24.0)).color(th.on_secondary_container))
        },
    );
    ListItem(
        l10n::text(title),
        description,
        None,
        Some(tile),
        None,
        Some(Rc::new(click)),
        None,
        ListItemConfig {
            enabled,
            supporting_font_size: Some(th.typography.body_small.font_size),
            ..Default::default()
        },
    )
    .modifier(Modifier::new().alpha(if enabled { 1.0 } else { 0.5 }))
}

fn reload_sections(request: &Request<Vec<SpaceSection>>, store: &Store) {
    request.start(store, |core| async move { core.list_sections().await });
}

fn refresh_hierarchy(store: &Store, space: &str) {
    store.load_space_hierarchy(space, None);
}

fn reorder_button(
    store: &Rc<Store>,
    update: &Rc<Request<bool>>,
    success: &Rc<Signal<Option<(&'static str, String)>>>,
    error: &Rc<Signal<Option<&'static str>>>,
    tag: &str,
    index: usize,
    icon: repose_material::Symbol,
    enabled: bool,
    label_key: &str,
) -> View {
    let (store, update, tag) = (store.clone(), update.clone(), tag.to_owned());
    let (success, error) = (success.clone(), error.clone());
    IconButton(
        Icon(icon).size(Sp(24.0)),
        move || {
            let tag = tag.clone();
            success.set(None);
            error.set(Some("failed_to_reorder_sections"));
            update.start(&store, move |core| async move {
                core.move_section(tag, index as u32).await?;
                Ok(false)
            });
        },
        IconButtonConfig {
            enabled,
            ..Default::default()
        },
    )
    .semantics(Semantics::new(Role::Button).with_label(l10n::text(label_key)))
}
