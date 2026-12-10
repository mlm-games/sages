use repose_core::{FontWeight, PaddingValues, TextAlign, prelude::*};
use repose_material::{
    Icon, Symbol,
    material3::{
        Button, ButtonConfig, DialogState, OutlinedButton, Scaffold, ScaffoldConfig, Surface,
        SurfaceConfig, TopAppBar, TopAppBarColors, TopAppBarConfig,
    },
};
use repose_ui::*;
use sages_core::{RoomJoinRule, RoomPreview, RoomPreviewMembership as Membership};
use std::rc::Rc;

use super::layout::*;
use crate::{
    components::{
        avatar::avatar,
        core::{empty_state, icon_button, pad_hv},
        sheets::{decline_invite_dialog, open_decline_invite},
    },
    l10n,
    request::Request,
    store::{Route, Store},
    symbols::Symbols,
};

fn status_note(text: String, icon: repose_material::Symbol, error: bool) -> View {
    let th = theme();
    let color = if error {
        th.error
    } else {
        th.on_surface_variant
    };
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            color: if error {
                th.error_container
            } else {
                th.surface_container_highest
            },
            shape_radius: th.shapes.medium,
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(Dp(16.0), Dp(12.0)))
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER))
            .child((
                Icon(icon).size(Sp(20.0)).color(color),
                Text(text.clone())
                    .size(th.typography.body_medium)
                    .color(color),
            ))
        },
    )
}

fn centered_note(text: String, error: bool) -> View {
    let th = theme();
    Text(text)
        .size(if error {
            th.typography.body_medium
        } else {
            th.typography.label_medium
        })
        .color(if error {
            th.error
        } else {
            th.on_surface_variant
        })
        .text_align(TextAlign::Center)
        .modifier(Modifier::new().fill_max_width())
}

fn full_width_button(text: String, enabled: bool, click: impl Fn() + 'static) -> View {
    Button(
        Modifier::new().fill_max_width(),
        click,
        ButtonConfig {
            enabled,
            ..Default::default()
        },
        move || Text(text.clone()),
    )
}

pub fn join_room_screen(store: Rc<Store>, link: crate::matrix_links::RoomLink) -> View {
    let crate::matrix_links::RoomLink {
        target,
        event_id,
        via,
    } = link;
    let data = remember_with_key(
        format!("preview:{target}:{via:?}"),
        Request::<RoomPreview>::new,
    );
    let reload: Rc<dyn Fn()> = Rc::new({
        let (s, r, id, via) = (store.clone(), data.clone(), target.clone(), via.clone());
        move || {
            let (id, via) = (id.clone(), via.clone());
            r.start(&s, move |c| async move { c.room_preview(id, via).await });
        }
    });
    let action = remember_with_key(format!("preview:action:{target}"), Request::<bool>::new);
    let decline = remember_with_key("preview:decline", DialogState::new);
    if store.decline_invite.get().is_some() != decline.is_visible() {
        if store.decline_invite.get().is_some() {
            decline.show();
        } else {
            decline.dismiss();
        }
    }
    let result = data.value();
    if result.is_none() && !data.pending() {
        reload();
    }
    let mut bottom = None;
    let is_space = store.spaces.get().iter().any(|s| s.room_id == target)
        || store
            .space_children
            .get()
            .iter()
            .any(|s| s.room_id == target && s.is_space)
        || store
            .rooms
            .get()
            .iter()
            .any(|r| r.room_id == target && r.is_space);
    let title = result
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|info| {
            info.name
                .clone()
                .or_else(|| info.canonical_alias.clone())
                .unwrap_or_else(|| info.room_id.clone())
        })
        .unwrap_or_else(|| target.clone());
    let back = store.clone();
    let bar = TopAppBar(
        Text(title)
            .size(theme().typography.title_large)
            .max_lines(1)
            .overflow_ellipsize(),
        None,
        Some(icon_button(Symbols::arrow_back, move || back.pop_route())),
        vec![],
        TopAppBarConfig {
            colors: TopAppBarColors {
                container_color: theme().surface_container_low,
                scrolled_container_color: theme().surface_container_low,
                ..TopAppBarColors::default()
            },
            ..Default::default()
        },
    );
    let body = match result {
        None => loading(),
        Some(Err(e)) => empty_state(
            Icon(Symbols::error)
                .size(Sp(64.0))
                .color(theme().on_surface_variant.with_alpha_f32(0.6)),
            l10n::text("failed_to_load_room_info"),
            Some(e.clone()),
            Some(super::layout::button(
                l10n::text("retry"),
                true,
                move || reload(),
            )),
        ),
        Some(Ok(info)) => {
            let id = info.room_id.clone();
            let name = info
                .name
                .clone()
                .or(info.canonical_alias.clone())
                .unwrap_or_else(|| id.clone());
            let s = store.clone();
            let open_id = id.clone();
            let open_name = name.clone();
            let open: Rc<dyn Fn()> = Rc::new(move || {
                if is_space {
                    s.push_route(Route::SpaceDetail {
                        space_id: open_id.clone(),
                        name: open_name.clone(),
                    });
                } else {
                    s.open_room(&open_id, event_id.clone());
                }
            });
            if let Some(done) = action.take() {
                match done {
                    Ok(joined) if *joined => open(),
                    Ok(_) => reload(),
                    Err(e) => crate::app::show_snackbar(e),
                }
            }
            let invited = matches!(info.membership, Some(Membership::Invited));
            let knock = !invited
                && matches!(
                    info.join_rule,
                    Some(RoomJoinRule::Knock | RoomJoinRule::KnockRestricted)
                );
            let mut actions = Vec::new();
            match info.membership {
                Some(Membership::Joined) => {
                    actions.push(full_width_button(l10n::text("view"), true, move || open()))
                }
                Some(Membership::Banned) => actions.push(status_note(
                    l10n::text("you_are_banned_from_this_room"),
                    Symbols::block,
                    true,
                )),
                Some(Membership::Knocked) => actions.push(status_note(
                    l10n::text("knock_request_sent_waiting_for_approval"),
                    Symbols::mail,
                    false,
                )),
                _ => {
                    let (s, invite_id, invite_name) = (store.clone(), id.clone(), name.clone());
                    let accept = {
                        let s = store.clone();
                        let target = target.clone();
                        let action = action.clone();
                        move || {
                            let target = target.clone();
                            action.start(&s, move |c| async move {
                                c.accept_invite(target).await?;
                                Ok(true)
                            });
                        }
                    };
                    if invited {
                        actions.push(centered_note(
                            l10n::text("you_are_invited_to_this_room"),
                            false,
                        ));
                        actions.push(Row(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                            OutlinedButton(
                                Modifier::new().weight(1.0),
                                move || {
                                    open_decline_invite(&s, invite_id.clone(), invite_name.clone())
                                },
                                ButtonConfig {
                                    enabled: !action.pending(),
                                    ..Default::default()
                                },
                                || Text(l10n::text("decline")),
                            ),
                            Button(
                                Modifier::new().weight(1.0),
                                accept,
                                ButtonConfig {
                                    enabled: !action.pending(),
                                    ..Default::default()
                                },
                                || Text(l10n::text("accept")),
                            ),
                        )));
                    } else {
                        let s = store.clone();
                        let target = target.clone();
                        let via = via.clone();
                        if matches!(info.join_rule, Some(RoomJoinRule::Invite)) {
                            actions.push(status_note(
                                l10n::text("invite_only"),
                                Symbols::lock,
                                false,
                            ));
                        } else {
                            if matches!(info.join_rule, Some(RoomJoinRule::Restricted)) {
                                actions.push(status_note(
                                    l10n::text("restricted_room_membership"),
                                    Symbols::lock,
                                    false,
                                ));
                            } else if knock {
                                actions.push(centered_note(
                                    l10n::text("knock_required_before_joining"),
                                    false,
                                ));
                            } else {
                                actions.push(centered_note(l10n::text("anyone_can_join"), false));
                            }
                            actions.push(full_width_button(
                                l10n::text(if knock { "knock" } else { "join" }),
                                !action.pending(),
                                move || {
                                    let (target, via) = (target.clone(), via.clone());
                                    action.start(&s, move |c| async move {
                                        if knock {
                                            c.knock(target, via).await?;
                                        } else {
                                            c.join_by_id_or_alias(target, via).await?;
                                        }
                                        Ok(!knock)
                                    });
                                },
                            ));
                        }
                    }
                }
            }
            bottom = Some(Surface(
                SurfaceConfig {
                    modifier: Modifier::new().fill_max_width(),
                    color: theme().surface_container_low,
                    ..Default::default()
                },
                move || {
                    Column(
                        Modifier::new()
                            .fill_max_width()
                            .padding_values(pad_hv(Dp(24.0), Dp(12.0)))
                            .gap(Dp(8.0)),
                    )
                    .with_children(actions)
                },
            ));
            let mut content = vec![
                avatar(
                    &store,
                    &name,
                    info.avatar_url.as_deref(),
                    Dp(120.0),
                    theme().primary_container,
                    theme().on_primary_container,
                ),
                Text(name.clone())
                    .size(theme().typography.headline_small)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_align(TextAlign::Center),
            ];
            if let Some(alias) = &info.canonical_alias
                && alias != &name
            {
                content.push(
                    Text(alias.clone())
                        .size(theme().typography.body_medium)
                        .color(theme().primary)
                        .single_line()
                        .overflow_ellipsize(),
                );
            }
            content.push(
                Text(l10n::text_with(
                    "members",
                    &[&info.member_count.to_string()],
                ))
                .size(theme().typography.body_medium)
                .color(theme().on_surface_variant),
            );
            if !info.heroes.is_empty() {
                let heroes: Vec<View> = info
                    .heroes
                    .iter()
                    .take(6)
                    .enumerate()
                    .map(|(index, h)| {
                        let pic = avatar(
                            &store,
                            h.display_name.as_deref().unwrap_or(&h.user_id),
                            h.avatar_url.as_deref(),
                            Dp(40.0),
                            theme().primary_container,
                            theme().on_primary_container,
                        );
                        if index == 0 {
                            pic
                        } else {
                            Box(Modifier::new().width(Dp(28.0)).clip_to_bounds()).child(
                                Box(Modifier::new()
                                    .absolute()
                                    .offset_left(Dp(-12.0 * index as f32)))
                                .child(pic),
                            )
                        }
                    })
                    .collect();
                let mut pile =
                    Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(heroes);
                if info.heroes.len() > 6 {
                    pile = pile.child(
                        Text(format!("+{}", info.heroes.len() - 6))
                            .size(theme().typography.label_large)
                            .color(theme().on_surface_variant)
                            .modifier(Modifier::new().padding_values(PaddingValues {
                                left: Dp(8.0),
                                ..PaddingValues::default()
                            })),
                    );
                }
                content.push(pile);
            }
            if let Some(topic) = &info.topic {
                content.push(Box(Modifier::new().height(Dp(8.0))));
                content.push(
                    Text(topic.clone())
                        .size(theme().typography.body_medium)
                        .text_align(TextAlign::Center)
                        .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp::ZERO))),
                );
            }
            scrolling(
                "preview:scroll",
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .align_items(AlignItems::CENTER)
                        .padding(Dp(24.0))
                        .gap(Dp(12.0)),
                )
                .with_children(content),
            )
        }
    };
    let frame = Scaffold(
        move |padding: PaddingValues| {
            Box(Modifier::new().fill_max_size().padding_values(padding)).child(body.clone())
        },
        ScaffoldConfig {
            top_bar: Some(bar),
            bottom_bar: bottom,
            container_color: theme().surface_container_lowest,
            content_color: theme().on_surface,
            ..Default::default()
        },
    );
    stacked(frame, decline_invite_dialog(store, decline))
}
