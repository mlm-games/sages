use repose_core::{PaddingValues, TextAlign, prelude::*};
use repose_material::material3::*;
use repose_material::{Icon, Symbol};
use repose_ui::scroll::{HorizontalScrollArea, remember_horizontal_scroll_state};
use repose_ui::*;
use sages_core::{DirectoryUser, PublicRoom, RoomJoinRule, RoomPreview, RoomPreviewMembership};
use std::cell::RefCell;
use std::rc::Rc;
use web_time::Duration;

use super::layout::*;
use crate::{
    components::{avatar::avatar, core::icon_button},
    l10n,
    matrix_links::{MatrixLink, RoomLink},
    request::Request,
    store::{Route, Store},
    symbols::Symbols,
    theme,
};

#[derive(Default, Clone)]
struct Directory {
    users: Vec<DirectoryUser>,
    rooms: Vec<PublicRoom>,
    next: Option<String>,
    direct: Option<RoomLink>,
    direct_title: Option<String>,
    direct_subtitle: Option<String>,
}

fn room_via(target: &str, via: Vec<String>, space_servers: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |server: String| {
        if !server.is_empty() && !out.contains(&server) {
            out.push(server);
        }
    };
    for server in via {
        push(server);
    }
    if let Some(server) = target.split(':').nth(1) {
        push(server.to_owned());
    }
    for server in space_servers {
        push(server.clone());
    }
    out
}

fn extract_search_term(term: &str) -> String {
    match term.strip_prefix('#') {
        Some(rest) => rest.split(':').next().unwrap_or_default().to_owned(),
        None => term.to_owned(),
    }
}

fn direct_join_target(term: &str) -> Option<RoomLink> {
    let t = term.trim();
    if (t.starts_with('!') || t.starts_with('#')) && t.contains(':') {
        return Some(RoomLink::room(t.to_owned()));
    }
    match crate::matrix_links::parse(t) {
        Some(MatrixLink::Room(link)) => Some(link),
        _ => None,
    }
}

fn preview_subtitle(preview: &RoomPreview) -> String {
    match preview.membership {
        Some(RoomPreviewMembership::Joined) => l10n::text("already_joined"),
        Some(RoomPreviewMembership::Invited) => l10n::text("you_are_invited_to_this_room"),
        Some(RoomPreviewMembership::Knocked) => l10n::text("already_requested_access"),
        Some(RoomPreviewMembership::Banned) => l10n::text("you_are_banned_from_this_room"),
        _ => match preview.join_rule {
            Some(RoomJoinRule::Public) => l10n::text("anyone_can_join"),
            Some(RoomJoinRule::Knock | RoomJoinRule::KnockRestricted) => {
                l10n::text("knock_required_before_joining")
            }
            Some(RoomJoinRule::Restricted) => l10n::text("restricted_room_membership"),
            Some(RoomJoinRule::Invite) => l10n::text("invite_only"),
            None => l10n::text("join_rule_unavailable"),
        },
    }
}

fn lookup(
    store: &Store,
    data: &Request<Directory>,
    query: String,
    filter: usize,
    mut previous: Directory,
    space_servers: Vec<String>,
) {
    data.start(store, move |core| async move {
        let term_owned = query.trim().to_owned();
        let term = (!term_owned.is_empty()).then_some(term_owned.clone());
        let kind = [None, Some("rooms"), Some("spaces")][filter].map(str::to_owned);
        let first = previous.next.is_none();

        let (direct, direct_title, direct_subtitle) = if first {
            match direct_join_target(&term_owned) {
                Some(link) => {
                    let via = room_via(&link.target, link.via.clone(), &space_servers);
                    let (title, subtitle) = match core.room_preview(link.target.clone(), via).await
                    {
                        Ok(preview) => (
                            preview
                                .name
                                .clone()
                                .or_else(|| preview.canonical_alias.clone())
                                .unwrap_or_else(|| preview.room_id.clone()),
                            preview_subtitle(&preview),
                        ),
                        Err(e) => {
                            let message = e.to_string();
                            (
                                link.target.clone(),
                                if message.is_empty() {
                                    l10n::text("room_not_found")
                                } else {
                                    message
                                },
                            )
                        }
                    };
                    (Some(link), Some(title), Some(subtitle))
                }
                None => (None, None, None),
            }
        } else {
            (
                previous.direct.clone(),
                previous.direct_title.clone(),
                previous.direct_subtitle.clone(),
            )
        };

        let users = if first && filter == 0 {
            match &term {
                Some(q) => {
                    let mut out: Vec<DirectoryUser> = Vec::new();
                    if q.starts_with('@')
                        && q.contains(':')
                        && let Ok(user) = core.get_user_profile(q.clone()).await
                    {
                        out.push(user);
                    }
                    if let Ok(found) = core.search_users(q.clone(), 20).await {
                        out.extend(found);
                    }
                    let mut seen = std::collections::HashSet::new();
                    out.retain(|user| seen.insert(user.user_id.clone()));
                    out
                }
                None => Vec::new(),
            }
        } else {
            std::mem::take(&mut previous.users)
        };

        let search_term = term
            .as_deref()
            .map(extract_search_term)
            .filter(|value| !value.is_empty());
        let (rooms, next) = match core
            .public_rooms(None, search_term, 50, previous.next.clone(), kind)
            .await
        {
            Ok(page) => {
                let mut rooms = previous.rooms.clone();
                rooms.extend(page.rooms);
                (rooms, page.next_batch)
            }
            Err(_) => (
                if first {
                    Vec::new()
                } else {
                    previous.rooms.clone()
                },
                None,
            ),
        };

        Ok(Directory {
            users,
            rooms,
            next,
            direct,
            direct_title,
            direct_subtitle,
        })
    });
}

pub fn discover_screen(store: Rc<Store>) -> View {
    let query = remember_with_key("discover:term", || signal(String::new()));
    let filter = remember_with_key("discover:kind", || signal(0usize));
    let data = remember_with_key("discover:data", Request::<Directory>::new);
    let open_dm = remember_with_key("discover:dm", Request::<String>::new);
    let paging = remember_with_key("discover:paging", || signal(false));
    if let Some(result) = open_dm.take() {
        match result {
            Ok(id) => store.open_room(&id, None),
            Err(_) => crate::app::show_snackbar(l10n::text("failed_to_start_conversation")),
        }
    }
    let space_servers: Vec<String> = {
        let mut servers: Vec<String> = Vec::new();
        for entry in store.rooms.get().iter() {
            if entry.is_space
                && let Some(server) = entry.room_id.split(':').nth(1)
                && !server.is_empty()
                && !servers.iter().any(|held| held == server)
            {
                servers.push(server.to_owned());
            }
        }
        servers
    };
    let submitted = remember_with_key("discover:submitted", || {
        RefCell::new(None::<(String, usize)>)
    });
    let kind = filter.get();
    let debounced = repose_core::debounce::debounced_signal_with_key(
        "discover:query",
        (*query).clone(),
        Duration::from_millis(300),
    )
    .get();
    if debounced == query.get() && submitted.borrow().as_ref() != Some(&(debounced.clone(), kind)) {
        *submitted.borrow_mut() = Some((debounced.clone(), kind));
        lookup(
            &store,
            &data,
            debounced.clone(),
            kind,
            Directory::default(),
            space_servers.clone(),
        );
    }
    if !data.pending() && paging.get() {
        paging.set_neq(false);
    }
    let is_paging = paging.get() && data.pending();
    let busy = data.pending() && !is_paging;
    let term = query.get();
    let query_signal = query.clone();
    let input = OutlinedTextField(
        Modifier::new().fill_max_width(),
        term.clone(),
        move |v| query_signal.set(v),
        OutlinedTextFieldConfig {
            label: Some(l10n::text(if kind == 2 {
                "search_spaces"
            } else {
                "search_users_or_rooms"
            })),
            placeholder: Some(l10n::text("search_placeholder")),
            single_line: true,
            leading_icon: Some(Icon(Symbols::search)),
            trailing_icon: (!term.is_empty()).then(|| {
                let clear = query.clone();
                icon_button(Symbols::close, move || clear.set(String::new()))
            }),
            ..Default::default()
        },
    );
    let chip_icons = [Symbols::apps, Symbols::group, Symbols::workspaces];
    let chips = ["rooms_and_spaces", "public_rooms", "spaces"]
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let submitted = submitted.clone();
            let lookup_store = store.clone();
            let lookup_data = data.clone();
            let lookup_servers = space_servers.clone();
            let q = query.clone();
            let f = filter.clone();
            FilterChip(
                i == kind,
                move || {
                    let next = if i == kind && i != 0 { 0 } else { i };
                    f.set_neq(next);
                    let current = q.get();
                    *submitted.borrow_mut() = Some((current.clone(), next));
                    lookup(
                        &lookup_store,
                        &lookup_data,
                        current,
                        next,
                        Directory::default(),
                        lookup_servers.clone(),
                    );
                },
                Text(l10n::text(key)),
                Some(Icon(chip_icons[i]).size(Sp(18.0))),
                None,
                Default::default(),
            )
        })
        .collect();
    let chips_row = HorizontalScrollArea(
        Modifier::new().fill_max_width(),
        remember_horizontal_scroll_state("discover:chips"),
        Row(Modifier::new().gap(Dp(8.0))).with_children(chips),
    );
    let mut controls_children: Vec<View> = vec![input, chips_row];
    if busy {
        controls_children.push(WavyProgressIndicator(
            None,
            WavyProgressIndicatorConfig {
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
        ));
    }
    let controls = Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .gap(Dp(12.0)),
    )
    .with_children(controls_children);

    let mut items = Vec::new();
    let mut banner: Option<String> = None;
    let result = data.value();
    let (users_empty, rooms_empty) = match &result {
        Some(Ok(found)) => (found.users.is_empty(), found.rooms.is_empty()),
        _ => (true, true),
    };
    if let Some(Ok(found)) = &result {
        if let Some(link) = &found.direct {
            let s = store.clone();
            let link = link.clone();
            let title = found
                .direct_title
                .clone()
                .unwrap_or_else(|| link.target.clone());
            let subtitle = found
                .direct_subtitle
                .clone()
                .unwrap_or_else(|| l10n::text("join_this_room"));
            let show_target = found.direct_title.is_some() && link.target != title;
            let target_text = link.target.clone();
            items.push(Card(
                CardConfig {
                    modifier: Modifier::new()
                        .fill_max_width()
                        .clickable()
                        .on_click(move || s.push_route(Route::JoinRoom(link.clone()))),
                    container_color: theme().primary_container,
                    content_color: theme().on_primary_container,
                    ..Default::default()
                },
                move || {
                    let th = theme();
                    Row(Modifier::new()
                        .fill_max_width()
                        .padding_values(crate::components::core::pad_hv(
                            theme::spacing::LG,
                            theme::spacing::MD,
                        ))
                        .align_items(AlignItems::CENTER))
                    .child((
                        Icon(Symbols::meeting_room).color(th.primary),
                        Box(Modifier::new().width(theme::spacing::LG)),
                        Column(Modifier::new().weight(1.0)).child((
                            Text(title.clone()).type_style(th.typography.title_medium),
                            Text(subtitle.clone()).type_style(th.typography.body_large),
                            if show_target {
                                Text(target_text.clone())
                                    .type_style(th.typography.body_small)
                                    .color(th.on_surface_variant)
                            } else {
                                Box(Modifier::new())
                            },
                        )),
                        Box(Modifier::new().width(theme::spacing::LG)),
                        Icon(Symbols::chevron_right).color(th.on_surface_variant),
                    ))
                },
            ));
        }
        if !found.users.is_empty() {
            items.push(
                Text(l10n::text("users"))
                    .type_style(theme().typography.title_small)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        top: Dp(8.0),
                        ..PaddingValues::default()
                    })),
            );
            for user in &found.users {
                let s = store.clone();
                let op = open_dm.clone();
                let id = user.user_id.clone();
                let name = user.display_name.clone().unwrap_or_else(|| id.clone());
                let pic = crate::components::avatar::palette_avatar(
                    &s,
                    &name,
                    user.avatar_url.as_deref(),
                    Dp(40.0),
                    &user.user_id,
                );
                let supporting = user
                    .display_name
                    .as_deref()
                    .filter(|display| !display.trim().is_empty())
                    .map(|_| id.clone());
                items.push(Card(
                    CardConfig {
                        modifier: Modifier::new().fill_max_width(),
                        ..Default::default()
                    },
                    move || {
                        ListItem(
                            name.clone(),
                            supporting.clone(),
                            None,
                            Some(pic),
                            Some(TextButton(
                                Modifier::new(),
                                move || {
                                    let id = id.clone();
                                    op.start(&s, move |c| async move { c.ensure_dm(id).await });
                                },
                                Default::default(),
                                || Text(l10n::text("message")),
                            )),
                            None,
                            None,
                            ListItemConfig {
                                supporting_max_lines: Some(1),
                                supporting_ellipsis: true,
                                ..Default::default()
                            },
                        )
                    },
                ));
            }
        }
        if !found.rooms.is_empty() {
            items.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        top: Dp(8.0),
                        ..PaddingValues::default()
                    })
                    .justify_content(JustifyContent::SPACE_BETWEEN)
                    .align_items(AlignItems::CENTER))
                .child((
                    Text(l10n::text(
                        ["rooms_and_spaces", "public_rooms", "spaces"][kind],
                    ))
                    .type_style(theme().typography.title_small),
                    Text(l10n::text_with("found", &[&found.rooms.len().to_string()]))
                        .type_style(theme().typography.body_small)
                        .color(theme().on_surface_variant),
                )),
            );
            for room in &found.rooms {
                let th = theme();
                let id = room.room_id.clone();
                let s = store.clone();
                let name = room
                    .name
                    .clone()
                    .or_else(|| room.alias.clone())
                    .unwrap_or_else(|| id.clone());
                if let Some(url) = room.avatar_url.as_deref() {
                    s.request_image(url, crate::components::avatar::avatar_px(Dp(40.0)));
                }
                let leading: View = match room.avatar_url.as_deref() {
                    Some(url)
                        if s.image_handle(&format!(
                            "{}@{}",
                            url,
                            crate::components::avatar::avatar_px(Dp(40.0))
                        ))
                        .is_some() =>
                    {
                        avatar(
                            &s,
                            &name,
                            Some(url),
                            Dp(40.0),
                            th.primary_container,
                            th.on_primary_container,
                        )
                    }
                    _ => Icon(if room.is_space {
                        Symbols::workspaces
                    } else {
                        Symbols::group
                    }),
                };
                let mut lines: Vec<View> = vec![
                    Text(name.clone())
                        .type_style(th.typography.body_large)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ];
                if room.is_space {
                    lines.push(
                        Text(l10n::text("spaces"))
                            .type_style(th.typography.label_medium)
                            .color(th.primary),
                    );
                }
                if let Some(alias) = &room.alias
                    && Some(alias) != room.name.as_ref()
                {
                    lines.push(
                        Text(alias.clone())
                            .type_style(th.typography.body_small)
                            .color(th.primary)
                            .max_lines(1)
                            .overflow_ellipsize(),
                    );
                }
                if let Some(topic) = room.topic.clone().filter(|topic| !topic.trim().is_empty()) {
                    lines.push(
                        Text(topic)
                            .type_style(th.typography.body_small)
                            .color(th.on_surface_variant)
                            .max_lines(2)
                            .overflow_ellipsize(),
                    );
                }
                let target = room.alias.clone().unwrap_or_else(|| id.clone());
                let via = room_via(&target, Vec::new(), &space_servers);
                items.push(Card(
                    CardConfig {
                        modifier: Modifier::new().fill_max_width().clickable().on_click(
                            move || {
                                s.push_route(Route::JoinRoom(RoomLink {
                                    via: via.clone(),
                                    ..RoomLink::room(target.clone())
                                }))
                            },
                        ),
                        ..Default::default()
                    },
                    move || {
                        Row(Modifier::new()
                            .fill_max_width()
                            .padding_values(crate::components::core::pad_hv(
                                theme::spacing::LG,
                                theme::spacing::MD,
                            ))
                            .align_items(AlignItems::CENTER))
                        .child((
                            leading,
                            Box(Modifier::new().width(theme::spacing::LG)),
                            Column(Modifier::new().weight(1.0).min_width(Dp::ZERO))
                                .with_children(lines),
                            Box(Modifier::new().width(theme::spacing::LG)),
                            Icon(Symbols::chevron_right).color(th.on_surface_variant),
                        ))
                    },
                ));
            }
            if found.next.is_some() {
                let load_more: View = if is_paging {
                    Box(Modifier::new()
                        .fill_max_width()
                        .padding_values(PaddingValues {
                            top: Dp(8.0),
                            bottom: Dp(8.0),
                            ..PaddingValues::default()
                        })
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER))
                    .child(LoadingIndicator(
                        None,
                        LoadingIndicatorConfig {
                            modifier: Modifier::new().size(Dp(24.0), Dp(24.0)),
                            ..Default::default()
                        },
                    ))
                } else {
                    let s = store.clone();
                    let d = data.clone();
                    let q = term.clone();
                    let servers = space_servers.clone();
                    let previous: Directory = (**found).clone();
                    Box(Modifier::new()
                        .fill_max_width()
                        .padding_values(PaddingValues {
                            top: Dp(8.0),
                            bottom: Dp(8.0),
                            ..PaddingValues::default()
                        })
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER))
                    .child(OutlinedButton(
                        Modifier::new(),
                        move || {
                            paging.set_neq(true);
                            lookup(&s, &d, q.clone(), kind, previous.clone(), servers.clone());
                        },
                        ButtonConfig::default(),
                        || {
                            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child(
                                (
                                    Icon(Symbols::expand_more).size(Sp(18.0)),
                                    Text(l10n::text("load_more_rooms")),
                                ),
                            )
                        },
                    ))
                };
                items.push(load_more);
            }
        }
    } else if let Some(Err(e)) = &result {
        banner = Some(e.clone());
    }
    let direct_missing =
        matches!(&result, Some(Ok(found)) if found.direct.is_none()) || result.is_none();
    if !busy && users_empty && rooms_empty && direct_missing {
        let blank = term.trim().is_empty();
        if !blank {
            items.push(empty_card(
                Text(l10n::text_with("no_results_for", &[term.trim()]))
                    .type_style(theme().typography.title_medium)
                    .text_align(TextAlign::Center),
                Some(
                    Text(l10n::text("try_different_search_term"))
                        .type_style(theme().typography.body_medium)
                        .color(theme().on_surface_variant)
                        .text_align(TextAlign::Center),
                ),
            ));
        } else if kind != 0 {
            items.push(empty_card(
                Text(l10n::text(if kind == 2 {
                    "no_spaces_found"
                } else {
                    "no_rooms_found"
                }))
                .type_style(theme().typography.title_medium)
                .text_align(TextAlign::Center),
                None,
            ));
        } else {
            items.push(search_hint_card());
        }
    }
    let bar_colors = TopAppBarColors {
        container_color: theme().surface_container_low,
        scrolled_container_color: theme().surface_container_low,
        ..Default::default()
    };
    Scaffold(
        move |padding| {
            Column(Modifier::new().fill_max_size().padding_values(padding)).child((
                controls.clone(),
                Box(Modifier::new().fill_max_width().weight(1.0)).child(scrolling(
                    "discover:list",
                    Column(
                        Modifier::new()
                            .fill_max_width()
                            .padding_values(crate::components::core::pad_h(Dp(16.0)))
                            .gap(Dp(8.0)),
                    )
                    .with_children(items.clone()),
                )),
                crate::components::core::status_banner(
                    banner.clone(),
                    crate::components::core::BannerType::Error,
                ),
            ))
        },
        ScaffoldConfig {
            top_bar: Some(toolbar_with_colors(
                &store,
                l10n::text("discover"),
                vec![],
                bar_colors,
            )),
            container_color: theme().surface_container_lowest,
            content_color: theme().on_surface,
            ..Default::default()
        },
    )
}

fn empty_card(title: View, subtitle: Option<View>) -> View {
    Card(
        CardConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: theme().surface_variant,
            ..Default::default()
        },
        move || {
            let mut children: Vec<View> = vec![
                Icon(Symbols::search_off)
                    .size(Sp(48.0))
                    .color(theme().on_surface_variant),
                title,
            ];
            if let Some(subtitle) = subtitle {
                children.push(subtitle);
            }
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(24.0))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::CENTER),
            )
            .with_children(children)
        },
    )
}

fn search_hint_card() -> View {
    let hint = |icon: Symbol, example: &'static str, description: String| {
        Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(12.0))
            .align_items(AlignItems::START))
        .child((
            Icon(icon).size(Sp(20.0)).color(theme().primary),
            Column(Modifier::new().weight(1.0)).child((
                Text(example.to_owned())
                    .type_style(theme().typography.body_medium)
                    .color(theme().primary),
                Text(description)
                    .type_style(theme().typography.body_small)
                    .color(theme().on_surface_variant),
            )),
        ))
    };
    Card(
        CardConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: theme().surface_container_low,
            ..Default::default()
        },
        move || {
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .gap(Dp(12.0)),
            )
            .child((
                Text(l10n::text("search_tips")).type_style(theme().typography.title_medium),
                hint(
                    Symbols::tag,
                    "#linux:matrix.org",
                    l10n::text("join_room_by_alias"),
                ),
                hint(
                    Symbols::person,
                    "@username:server.com",
                    l10n::text("start_dm_with_user"),
                ),
                hint(
                    Symbols::search,
                    "programming",
                    l10n::text("search_rooms_by_topic"),
                ),
                hint(
                    Symbols::link,
                    "https://matrix.to/#/...",
                    l10n::text("paste_matrix_link"),
                ),
            ))
        },
    )
}
