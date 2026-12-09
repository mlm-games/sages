use std::rc::Rc;

use repose_core::{FontWeight, ImageFit, prelude::*};
use repose_material::{Icon, material3::*};
use repose_ui::*;

use super::layout::*;
use crate::{
    components::core::icon_button,
    l10n,
    store::{Command, Route, Store},
    symbols::Symbols,
};

pub fn spaces_screen(store: Rc<Store>) -> View {
    let spaces = store.spaces.get();
    let query = remember_with_key("spaces:query", || signal(String::new()));
    let search = query.get();
    let create_open = remember_with_key("spaces:create-open", DialogState::new);
    let create_name = remember_with_key("spaces:create-name", || signal(String::new()));
    let create_topic = remember_with_key("spaces:create-topic", || signal(String::new()));
    let create_public = remember_with_key("spaces:create-public", || signal(false));

    let reload = store.clone();
    let bar = toolbar(
        &store,
        l10n::text("spaces"),
        vec![icon_button(Symbols::refresh, move || {
            let _ = reload.commands.send(Command::LoadSpaces);
        })],
    );
    let filter = search.trim().to_lowercase();
    let term = query.clone();
    let clear = query.clone();
    let field = Box(Modifier::new()
        .fill_max_width()
        .min_height(Dp(72.0))
        .flex_shrink(0.0)
        .padding_values(crate::components::core::pad_hv(Dp(16.0), Dp(8.0))))
    .child(OutlinedTextField(
        Modifier::new().fill_max_width(),
        search.clone(),
        move |v| term.set(v),
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text("search_spaces")),
            shape_radius: Some(theme().shapes.large),
            leading_icon: Some(Icon(Symbols::search).size(Sp(20.0))),
            trailing_icon: (!search.is_empty())
                .then(|| icon_button(Symbols::close, move || clear.set(String::new()))),
            ..Default::default()
        },
    ));

    let mut items = Vec::new();
    let invited: Vec<_> = store
        .rooms
        .get()
        .into_iter()
        .filter(|r| {
            r.is_invited
                && r.is_space
                && (filter.is_empty()
                    || r.name.to_lowercase().contains(&filter)
                    || r.room_id.to_lowercase().contains(&filter))
        })
        .collect();
    let invited_count = invited.len();
    if invited_count > 0 {
        items.push(crate::components::core::section_header(
            l10n::text("invites"),
            Some(invited_count),
            Some(Icon(Symbols::mail).size(Sp(16.0)).color(theme().primary)),
        ));
        for space in invited {
            let id = space.room_id.clone();
            let name = space.name.clone();
            let nav = store.clone();
            items.push(action_row(
                name,
                space.topic.clone(),
                Symbols::mail,
                move || {
                    nav.push_route(Route::JoinRoom(crate::matrix_links::RoomLink::room(
                        id.clone(),
                    )))
                },
            ));
        }
    }
    let visible: Vec<_> = spaces
        .into_iter()
        .filter(|s| {
            filter.is_empty()
                || s.name.to_lowercase().contains(&filter)
                || s.room_id.to_lowercase().contains(&filter)
        })
        .collect();
    if visible.is_empty() && invited_count == 0 {
        items.push(crate::components::core::empty_state(
            Icon(Symbols::workspaces).size(Sp(64.0)),
            l10n::text(if search.trim().is_empty() {
                "no_spaces_yet"
            } else {
                "no_spaces_found"
            }),
            Some(l10n::text(if search.trim().is_empty() {
                "create_space_subtitle"
            } else {
                "try_different_search"
            })),
            None,
        ));
    }
    for space in visible {
        let id = space.room_id.clone();
        let name = space.name.clone();
        let nav = store.clone();
        items.push(space_card(&store, &space, move || {
            nav.push_route(Route::SpaceDetail {
                space_id: id.clone(),
                name: name.clone(),
            });
        }));
    }

    let open = create_open.clone();
    let floating = ExtendedFAB(
        Some(Icon(Symbols::add)),
        l10n::text("create_space"),
        move || open.show(),
        FABConfig::default(),
    );
    let results = Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .gap(Dp(12.0)),
    )
    .with_children(items);
    let body = Column(Modifier::new().fill_max_size()).child((
        field,
        Box(Modifier::new().fill_max_width().weight(1.0)).child(scrolling("spaces:list", results)),
    ));
    let frame = Scaffold(
        move |padding| {
            Box(Modifier::new().fill_max_size().padding_values(padding)).child(body.clone())
        },
        ScaffoldConfig {
            top_bar: Some(bar),
            floating_action_button: Some(floating),
            ..Default::default()
        },
    );

    let name = create_name.get();
    let topic = create_topic.get();
    let public = create_public.get();
    let confirm = {
        let st = store.clone();
        let n = name.clone();
        let t = topic.clone();
        let p = public;
        let state = create_open.clone();
        super::layout::button_with_icon(
            l10n::text("create_space"),
            Symbols::add,
            !n.trim().is_empty(),
            move || {
                let _ = st.commands.send(Command::CreateSpace {
                    name: n.clone(),
                    topic: if t.trim().is_empty() {
                        None
                    } else {
                        Some(t.clone())
                    },
                    is_public: p,
                    invitees: Vec::new(),
                });
                state.dismiss();
            },
        )
    };
    let body = Column(Modifier::new().fill_max_width().gap(Dp(8.0))).child((
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            name,
            {
                let f = create_name.clone();
                move |v| f.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("name")),
                single_line: true,
                ..Default::default()
            },
        ),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            topic,
            {
                let f = create_topic.clone();
                move |v| f.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("topic")),
                single_line: true,
                ..Default::default()
            },
        ),
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .child((
            Text(l10n::text("public")),
            Switch(
                public,
                {
                    let f = create_public.clone();
                    move |v| f.set(v)
                },
                SwitchConfig::default(),
            ),
        )),
    ));
    stacked(
        frame,
        form(create_open, l10n::text("create_space"), body, confirm),
    )
}

fn space_card(store: &Store, space: &sages_core::SpaceInfo, open: impl Fn() + 'static) -> View {
    let th = theme();
    let image = space.avatar_url.as_ref().and_then(|url| {
        store.request_image(url, 128);
        store.image_handle(&format!("{url}@128"))
    });
    let picture = Center(
        Modifier::new()
            .size(Dp(56.0), Dp(56.0))
            .clip_rounded(th.shapes.medium)
            .background(if image.is_some() {
                repose_core::Color::TRANSPARENT
            } else {
                th.primary_container
            }),
    )
    .child(
        image
            .map(|handle| Image(Modifier::new().fill_max_size(), handle).image_fit(ImageFit::Cover))
            .unwrap_or_else(|| {
                Icon(Symbols::workspaces)
                    .size(Sp(28.0))
                    .color(th.on_primary_container)
            }),
    );
    let mut heading = vec![
        Text(space.name.clone())
            .size(th.typography.title_medium)
            .font_weight(FontWeight::MEDIUM)
            .max_lines(1)
            .overflow_ellipsize(),
    ];
    if space.is_encrypted {
        heading.push(Icon(Symbols::lock).size(Sp(16.0)).color(th.primary));
    }
    if space.is_public {
        heading.push(Icon(Symbols::public).size(Sp(16.0)).color(th.tertiary));
    }
    let mut details = vec![
        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).with_children(heading),
    ];
    if let Some(topic) = space
        .topic
        .as_ref()
        .filter(|topic| !topic.trim().is_empty())
    {
        details.push(
            Text(topic.clone())
                .size(th.typography.body_small)
                .max_lines(2)
                .overflow_ellipsize()
                .color(th.on_surface_variant),
        );
    }
    details.push(
        Text(l10n::text_with(
            "members",
            &[&space.member_count.to_string()],
        ))
        .size(th.typography.label_small)
        .color(th.on_surface_variant)
        .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
            top: Dp(4.0),
            ..Default::default()
        })),
    );
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width().on_click(open),
            shape_radius: th.shapes.medium,
            color: th.surface_container_low,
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
                Column(Modifier::new().weight(1.0)).with_children(details.clone()),
                Icon(Symbols::chevron_right)
                    .size(Sp(24.0))
                    .color(th.on_surface_variant),
            ))
        },
    )
}
