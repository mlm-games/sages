use repose_core::{PaddingValues, prelude::*};
use repose_material::material3::*;
use repose_material::{Icon, Symbol};
use repose_ui::*;
use sages_core::{DirectoryUser, PublicRoom};
use std::rc::Rc;

use super::layout::*;
use crate::{
    components::{avatar::avatar, core::icon_button},
    l10n,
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
}

fn result_section(key: &str, count: usize) -> View {
    Row(Modifier::new()
        .fill_max_width()
        .padding(Dp(16.0))
        .justify_content(JustifyContent::SPACE_BETWEEN))
    .child((
        Text(l10n::text(key))
            .size(theme().typography.label_large)
            .font_weight(repose_core::FontWeight::MEDIUM)
            .color(theme().primary),
        Text(format!("{count} found"))
            .size(theme().typography.body_small)
            .color(theme().on_surface_variant),
    ))
}

fn lookup(
    store: &Store,
    data: &Request<Directory>,
    query: String,
    filter: usize,
    mut previous: Directory,
) {
    data.start(store, move |core| async move {
        let term = (!query.trim().is_empty()).then(|| query.trim().to_owned());
        let kind = [None, Some("rooms"), Some("spaces")][filter].map(str::to_owned);
        let first = previous.next.is_none();
        let users = async {
            if first
                && filter != 2
                && let Some(q) = &term
            {
                core.search_users(q.clone(), 20).await
            } else {
                Ok(previous.users)
            }
        };
        let (users, rooms) = tokio::join!(
            users,
            core.public_rooms(None, term.clone(), 50, previous.next, kind)
        );
        let rooms = rooms?;
        previous.rooms.extend(rooms.rooms);
        Ok(Directory {
            users: users?,
            rooms: previous.rooms,
            next: rooms.next_batch,
        })
    });
}

pub fn discover_screen(store: Rc<Store>) -> View {
    let query = remember_with_key("discover:term", || signal(String::new()));
    let filter = remember_with_key("discover:kind", || signal(0usize));
    let data = remember_with_key("discover:data", Request::<Directory>::new);
    let open_dm = remember_with_key("discover:dm", Request::<String>::new);
    if let Some(result) = open_dm.take() {
        match result {
            Ok(id) => store.open_room(&id, None),
            Err(e) => crate::app::show_snackbar(e),
        }
    }
    let update: Rc<dyn Fn(String, usize)> = Rc::new({
        let (q, f, data, s) = (query.clone(), filter.clone(), data.clone(), store.clone());
        move |term, kind| {
            q.set(term.clone());
            f.set_neq(kind);
            lookup(&s, &data, term, kind, Directory::default());
        }
    });
    if data.value().is_none() && !data.pending() {
        update(String::new(), filter.get());
    }
    let term = query.get();
    let kind = filter.get();
    let change = update.clone();
    let clear = update.clone();
    let input = OutlinedTextField(
        Modifier::new().fill_max_width(),
        term.clone(),
        move |v| change(v, kind),
        OutlinedTextFieldConfig {
            label: Some(l10n::text(if kind == 2 {
                "search_spaces"
            } else {
                "search_users_or_rooms"
            })),
            leading_icon: Some(Icon(Symbols::search)),
            trailing_icon: (!term.is_empty())
                .then(|| icon_button(Symbols::close, move || clear(String::new(), kind))),
            ..Default::default()
        },
    );
    let chip_icons = [Symbols::apps, Symbols::group, Symbols::workspaces];
    let chips = ["rooms_and_spaces", "public_rooms", "spaces"]
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let update = update.clone();
            let q = query.clone();
            FilterChip(
                i == kind,
                move || update(q.get(), i),
                Text(l10n::text(key)),
                Some(Icon(chip_icons[i]).size(Sp(18.0))),
                None,
                Default::default(),
            )
        })
        .collect();
    let controls = Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .gap(Dp(8.0)),
    )
    .child((
        input,
        FlowRow(
            Modifier::new().fill_max_width().gap(Dp(8.0)),
            Default::default(),
        )
        .with_children(chips),
    ));
    let mut items = Vec::new();
    let raw = term
        .trim()
        .trim_start_matches("https://matrix.to/#/")
        .split('?')
        .next()
        .unwrap_or_default();
    if raw.starts_with(['!', '#']) && raw.contains(':') {
        let s = store.clone();
        let id = raw.to_owned();
        items.push(action_row(
            l10n::text("join_room_by_address"),
            Some(id.clone()),
            Symbols::arrow_forward,
            move || {
                s.push_route(Route::JoinRoom(crate::matrix_links::RoomLink::room(
                    id.clone(),
                )))
            },
        ));
    }
    match data.value() {
        Some(Ok(result)) => {
            if !result.users.is_empty() {
                items.push(section("users"));
            }
            for user in &result.users {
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
                items.push(ListItem(
                    name,
                    supporting,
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
                    Default::default(),
                ));
            }
            if !result.rooms.is_empty() {
                items.push(result_section(
                    ["rooms_and_spaces", "public_rooms", "spaces"][kind],
                    result.rooms.len(),
                ));
            }
            for room in &result.rooms {
                let th = theme();
                let id = room.room_id.clone();
                let s = store.clone();
                let name = room
                    .name
                    .clone()
                    .or(room.alias.clone())
                    .unwrap_or_else(|| id.clone());
                let leading: View = match room.avatar_url.as_deref() {
                    Some(url) => avatar(
                        &s,
                        &name,
                        Some(url),
                        Dp(40.0),
                        th.primary_container,
                        th.on_primary_container,
                    ),
                    None => Icon(if room.is_space {
                        Symbols::workspaces
                    } else {
                        Symbols::group
                    }),
                };
                let mut lines: Vec<View> = vec![
                    Text(name.clone())
                        .size(th.typography.body_large)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ];
                if room.is_space {
                    lines.push(
                        Text(l10n::text("spaces"))
                            .size(th.typography.label_medium)
                            .color(th.primary),
                    );
                }
                if let Some(alias) = &room.alias
                    && Some(alias) != room.name.as_ref()
                {
                    lines.push(
                        Text(alias.clone())
                            .size(th.typography.body_small)
                            .color(th.primary)
                            .max_lines(1)
                            .overflow_ellipsize(),
                    );
                }
                if let Some(topic) = room.topic.clone().filter(|topic| !topic.trim().is_empty()) {
                    lines.push(
                        Text(topic)
                            .size(th.typography.body_small)
                            .color(th.on_surface_variant)
                            .max_lines(2)
                            .overflow_ellipsize(),
                    );
                }
                items.push(Card(
                    CardConfig {
                        modifier: Modifier::new().fill_max_width().on_click(move || {
                            s.push_route(Route::JoinRoom(crate::matrix_links::RoomLink::room(
                                id.clone(),
                            )))
                        }),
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
            if result.next.is_some() {
                if data.pending() {
                    items.push(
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
                        )),
                    );
                } else {
                    let s = store.clone();
                    let d = data.clone();
                    let q = term.clone();
                    items.push(super::layout::button_with_icon(
                        l10n::text("load_more_rooms"),
                        Symbols::expand_more,
                        true,
                        move || lookup(&s, &d, q.clone(), kind, (*result).clone()),
                    ));
                }
            }
        }
        Some(Err(e)) => {
            let q = term.clone();
            items.push(error(e, move || update(q.clone(), kind)));
        }
        None if data.pending() => items.push(loading()),
        _ => {}
    }
    if items.is_empty() {
        let hint = |icon: Symbol, example: &'static str, description: String| {
            Row(Modifier::new()
                .fill_max_width()
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER))
            .child((
                Icon(icon).size(Sp(20.0)).color(theme().on_surface_variant),
                Column(Modifier::new().weight(1.0)).child((
                    Text(example.to_owned()).size(theme().typography.body_large),
                    Text(description)
                        .size(theme().typography.body_small)
                        .color(theme().on_surface_variant),
                )),
            ))
        };
        items.push(Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width().padding(Dp(16.0)),
                color: theme().surface_container_low,
                shape_radius: Dp(16.0),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Text(l10n::text("search_tips")).size(theme().typography.title_medium),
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
        ));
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
                Box(Modifier::new().fill_max_width().weight(1.0))
                    .child(scrolling("discover:list", rows(items.clone()))),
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
