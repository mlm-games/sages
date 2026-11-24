use mages_core::{RoomJoinRule, RoomPreview, RoomPreviewMembership as Membership};
use repose_core::prelude::*;
use repose_material::material3::DialogState;
use repose_ui::*;
use std::rc::Rc;

use super::layout::*;
use crate::{
    components::{
        avatar::avatar,
        sheets::{decline_invite_dialog, open_decline_invite},
    },
    l10n,
    request::Request,
    store::{Route, Store},
};

pub fn join_room_screen(store: Rc<Store>, target: String) -> View {
    let data = remember_with_key(format!("preview:{target}"), Request::<RoomPreview>::new);
    let reload: Rc<dyn Fn()> = Rc::new({
        let (s, r, id) = (store.clone(), data.clone(), target.clone());
        move || {
            let id = id.clone();
            r.start(&s, move |c| async move { c.room_preview(id, vec![]).await });
        }
    });
    let action = remember_with_key(format!("preview:action:{target}"), Request::<bool>::new);
    let decline = remember_with_key("preview:decline", DialogState::new);
    if store.decline_invite.get().is_some() {
        decline.show();
    } else {
        decline.dismiss();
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
    let bar = toolbar(
        &store,
        l10n::text(if is_space { "join_space" } else { "join_room" }),
        vec![],
    );
    let body = match result {
        None => loading(),
        Some(Err(e)) => error(e, move || reload()),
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
                    s.open_room(&open_id, None);
                }
            });
            if let Some(done) = action.take() {
                match done {
                    Ok(joined) if *joined => open(),
                    Ok(_) => reload(),
                    Err(e) => crate::app::show_snackbar(e),
                }
            }
            let mut actions = Vec::new();
            match info.membership {
                Some(Membership::Joined) => {
                    actions.push(button(l10n::text("view"), true, move || open()))
                }
                Some(Membership::Banned) => {
                    actions.push(Text(l10n::text("you_are_banned_from_this_room")))
                }
                Some(Membership::Knocked) => {
                    actions.push(Text(l10n::text("knock_request_sent_waiting_for_approval")))
                }
                _ => {
                    let invited = matches!(info.membership, Some(Membership::Invited));
                    let knock = !invited
                        && matches!(
                            info.join_rule,
                            Some(RoomJoinRule::Knock | RoomJoinRule::KnockRestricted)
                        );
                    if invited {
                        let (s, id, name) = (store.clone(), id.clone(), name.clone());
                        actions.push(button(
                            l10n::text("decline"),
                            !action.pending(),
                            move || open_decline_invite(&s, id.clone(), name.clone()),
                        ));
                    }
                    let invite_only =
                        !invited && matches!(info.join_rule, Some(RoomJoinRule::Invite));
                    if invite_only {
                        actions.push(Text(l10n::text("invite_only")));
                    } else {
                        let s = store.clone();
                        let target = target.clone();
                        actions.push(button(
                            l10n::text(if invited {
                                "accept"
                            } else if knock {
                                "knock"
                            } else {
                                "join"
                            }),
                            !action.pending(),
                            move || {
                                let target = target.clone();
                                action.start(&s, move |c| async move {
                                    if knock {
                                        c.knock(target, vec![]).await?;
                                    } else if invited {
                                        c.accept_invite(target).await?;
                                    } else {
                                        c.join_by_id_or_alias(target, vec![]).await?;
                                    }
                                    Ok(!knock)
                                });
                            },
                        ));
                    }
                }
            }
            bottom = Some(
                Row(Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .gap(Dp(12.0))
                    .justify_content(JustifyContent::CENTER))
                .with_children(actions),
            );
            let mut content = vec![
                avatar(
                    &store,
                    &name,
                    info.avatar_url.as_deref(),
                    Dp(120.0),
                    theme().primary_container,
                    theme().on_primary_container,
                ),
                Text(name.clone()).size(theme().typography.headline_small),
            ];
            if let Some(alias) = &info.canonical_alias
                && alias != &name
            {
                content.push(Text(alias.clone()).color(theme().primary));
            }
            content.push(Text(l10n::text_with(
                "members",
                &[&info.member_count.to_string()],
            )));
            if !info.heroes.is_empty() {
                content.push(
                    Row(Modifier::new().gap(Dp(4.0))).with_children(
                        info.heroes
                            .iter()
                            .take(6)
                            .map(|h| {
                                avatar(
                                    &store,
                                    h.display_name.as_deref().unwrap_or(&h.user_id),
                                    h.avatar_url.as_deref(),
                                    Dp(32.0),
                                    theme().secondary_container,
                                    theme().on_secondary_container,
                                )
                            })
                            .collect(),
                    ),
                );
            }
            if let Some(topic) = &info.topic {
                content.push(Text(topic.clone()));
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
    stacked(
        page(bar, body, bottom),
        decline_invite_dialog(store, decline),
    )
}
