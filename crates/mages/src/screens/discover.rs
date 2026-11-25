use mages_core::{DirectoryUser, PublicRoom};
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::*;
use repose_ui::*;
use std::rc::Rc;

use super::layout::*;
use crate::{
    components::{avatar::avatar, core::icon_button},
    l10n,
    request::Request,
    store::{Route, Store},
    symbols::Symbols,
};

#[derive(Default, Clone)]
struct Directory {
    users: Vec<DirectoryUser>,
    rooms: Vec<PublicRoom>,
    next: Option<String>,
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
        if term.is_none() && kind.is_none() {
            return Ok(Directory::default());
        }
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
            core.public_rooms(None, term.clone(), 30, previous.next, kind)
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
                (i == kind).then(|| Icon(Symbols::check).size(Sp(18.0))),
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
                s.push_route(Route::JoinRoom {
                    room_id_or_alias: id.clone(),
                })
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
                let pic = avatar(
                    &s,
                    &name,
                    user.avatar_url.as_deref(),
                    Dp(44.0),
                    theme().primary_container,
                    theme().on_primary_container,
                );
                items.push(ListItem(
                    name,
                    Some(id.clone()),
                    None,
                    Some(pic),
                    None,
                    Some(Rc::new(move || {
                        let id = id.clone();
                        op.start(&s, move |c| async move { c.ensure_dm(id).await });
                    })),
                    None,
                    Default::default(),
                ));
            }
            if !result.rooms.is_empty() {
                items.push(section(
                    ["rooms_and_spaces", "public_rooms", "spaces"][kind],
                ));
            }
            for room in &result.rooms {
                let id = room.room_id.clone();
                let s = store.clone();
                let name = room
                    .name
                    .clone()
                    .or(room.alias.clone())
                    .unwrap_or_else(|| id.clone());
                let pic = avatar(
                    &s,
                    &name,
                    room.avatar_url.as_deref(),
                    Dp(48.0),
                    theme().primary_container,
                    theme().on_primary_container,
                );
                items.push(ListItem(
                    name,
                    room.topic.clone(),
                    Some(l10n::text_with(
                        "members",
                        &[&room.member_count.to_string()],
                    )),
                    Some(pic),
                    None,
                    Some(Rc::new(move || {
                        s.push_route(Route::JoinRoom {
                            room_id_or_alias: id.clone(),
                        })
                    })),
                    None,
                    Default::default(),
                ));
            }
            if result.next.is_some() {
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
        Some(Err(e)) => {
            let q = term.clone();
            items.push(error(e, move || update(q.clone(), kind)));
        }
        None if data.pending() => items.push(loading()),
        _ => {}
    }
    if items.is_empty() {
        items.push(crate::components::core::empty_state(
            Icon(Symbols::search).size(Sp(48.0)),
            l10n::text(if term.is_empty() && kind == 0 {
                "search_users_or_rooms"
            } else {
                "no_rooms_found"
            }),
            Some(l10n::text("search_placeholder")),
            None,
        ));
    }
    page(
        rows(vec![
            toolbar(&store, l10n::text("discover"), vec![]),
            controls,
        ]),
        scrolling("discover:list", rows(items)),
        None,
    )
}
