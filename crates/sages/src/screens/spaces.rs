use std::rc::Rc;

use repose_core::{FontWeight, ImageFit, PaddingValues, prelude::*};
use repose_material::{Icon, material3::*};
use repose_ui::*;

use super::layout::*;
use crate::{
    components::core::icon_button,
    l10n,
    store::{Command, Route, Store},
    symbols::Symbols,
};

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

pub fn spaces_screen(store: Rc<Store>) -> View {
    let spaces = store.spaces.get();
    let query = remember_with_key("spaces:query", || signal(String::new()));
    let search = query.get();
    let create_sheet = remember_with_key("spaces:create-sheet", || SheetState::new(Dp(640.0)));
    let invitees = remember_with_key("spaces:create-invitees", || signal(Vec::<String>::new()));
    let invitee_input = remember_with_key("spaces:create-invitee-input", || signal(String::new()));
    let creating = remember_with_key("spaces:create-creating", || signal(false));
    let create_name = remember_with_key("spaces:create-name", || signal(String::new()));
    let create_topic = remember_with_key("spaces:create-topic", || signal(String::new()));
    let create_public = remember_with_key("spaces:create-public", || signal(false));

    let reload = store.clone();
    let bar = toolbar(
        &store,
        l10n::text("spaces"),
        vec![
            IconButton(
                Icon(Symbols::refresh).size(Sp(24.0)),
                move || {
                    let _ = reload.commands.send(Command::LoadSpaces);
                },
                IconButtonConfig {
                    enabled: !store.spaces_loading.get(),
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("refresh"))),
        ],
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
            leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
            trailing_icon: (!search.is_empty()).then(|| {
                icon_button(Symbols::close, move || clear.set(String::new()))
                    .semantics(Semantics::new(Role::Button).with_label(l10n::text("clear")))
            }),
            ..Default::default()
        },
    ));

    let mut items = Vec::new();
    let invited: Vec<_> = store
        .rooms
        .get()
        .iter()
        .filter(|r| {
            r.is_invited
                && r.is_space
                && (filter.is_empty()
                    || r.name.to_lowercase().contains(&filter)
                    || r.room_id.to_lowercase().contains(&filter)
                    || r.topic
                        .as_deref()
                        .is_some_and(|topic| topic.to_lowercase().contains(&filter)))
        })
        .cloned()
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
            let nav = store.clone();
            let info = sages_core::SpaceInfo {
                room_id: space.room_id.clone(),
                name: space.name.clone(),
                topic: space.topic.clone(),
                topic_html: None,
                member_count: u64::from(space.member_count),
                is_encrypted: space.is_encrypted,
                is_public: false,
                avatar_url: space.avatar_url.clone(),
                canonical_alias: None,
            };
            items.push(space_card(&store, &info, move || {
                nav.push_route(Route::JoinRoom(crate::matrix_links::RoomLink::room(
                    id.clone(),
                )))
            }));
        }
    }
    let spaces_empty = spaces.is_empty();
    let visible: Vec<_> = spaces
        .into_iter()
        .filter(|s| {
            filter.is_empty()
                || s.name.to_lowercase().contains(&filter)
                || s.room_id.to_lowercase().contains(&filter)
                || s.topic
                    .as_deref()
                    .is_some_and(|topic| topic.to_lowercase().contains(&filter))
        })
        .collect();
    if store.spaces_loading.get() && spaces_empty && invited_count == 0 {
        items.push(crate::components::core::shimmer_list(8));
    } else if visible.is_empty() && invited_count == 0 {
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
    let show_cards = !(store.spaces_loading.get() && spaces_empty && invited_count == 0);
    for space in if show_cards { visible } else { Vec::new() } {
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

    let open = create_sheet.clone();
    let creating_open = creating.clone();
    let floating = ExtendedFAB(
        Some(Icon(Symbols::add)),
        l10n::text("create_space"),
        move || {
            creating_open.set(false);
            open.show();
        },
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
    let creating_now = creating.get();
    if creating_now && !create_sheet.is_visible() {
        creating.set(false);
    }
    let invitee_text = invitee_input.get();
    let invitee_valid = is_matrix_user_id(&invitee_text);
    let add_invitee: Rc<dyn Fn(String)> = {
        let list = invitees.clone();
        let input = invitee_input.clone();
        Rc::new(move |raw: String| {
            let value = raw.trim().to_owned();
            if is_matrix_user_id(&value) {
                let mut current = list.get();
                if !current.contains(&value) {
                    current.push(value);
                    list.set(current);
                }
                input.set(String::new());
            }
        })
    };
    let confirm_create: Rc<dyn Fn()> = {
        let st = store.clone();
        let name = create_name.clone();
        let topic = create_topic.clone();
        let public = create_public.clone();
        let list = invitees.clone();
        let sheet = create_sheet.clone();
        let creating = creating.clone();
        Rc::new(move || {
            let name = name.get();
            if name.trim().is_empty() {
                crate::app::show_snackbar(l10n::text("space_name_is_required"));
                return;
            }
            creating.set(true);
            let _ = st.commands.send(Command::CreateSpace {
                name,
                topic: {
                    let topic = topic.get();
                    if topic.trim().is_empty() {
                        None
                    } else {
                        Some(topic)
                    }
                },
                is_public: public.get(),
                invitees: list.get(),
            });
            sheet.dismiss();
        })
    };
    let invitee_chips: Vec<View> = invitees
        .get()
        .iter()
        .map(|invitee| {
            let list = invitees.clone();
            let value = invitee.clone();
            InputChip(
                false,
                || {},
                Text(invitee.clone()),
                None,
                None,
                Some(IconButton(
                    Icon(Symbols::close).size(Sp(14.0)),
                    move || {
                        let mut current = list.get();
                        current.retain(|x| x != &value);
                        list.set(current);
                    },
                    IconButtonConfig {
                        modifier: Modifier::new().size(Dp(18.0), Dp(18.0)),
                        enabled: !creating_now,
                        ..Default::default()
                    },
                )),
                Default::default(),
            )
        })
        .collect();
    let th = theme();
    let mut sheet_children: Vec<View> = vec![
        Text(l10n::text("create_space"))
            .type_style(th.typography.title_large)
            .font_weight(FontWeight::BOLD),
        Surface(
            SurfaceConfig {
                modifier: Modifier::new()
                    .size(Dp(80.0), Dp(80.0))
                    .align_self(AlignSelf::CENTER),
                shape_radius: Dp(16.0),
                color: th.primary_container,
                ..Default::default()
            },
            || {
                Box(Modifier::new()
                    .fill_max_size()
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(
                    Icon(Symbols::workspaces)
                        .size(Sp(40.0))
                        .color(th.on_primary_container),
                )
            },
        ),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            name.clone(),
            {
                let f = create_name.clone();
                move |v| f.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("space_name")),
                placeholder: Some(l10n::text("space_name_placeholder")),
                single_line: true,
                enabled: !creating_now,
                ..Default::default()
            },
        ),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            topic.clone(),
            {
                let f = create_topic.clone();
                move |v| f.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("topic_optional")),
                placeholder: Some(l10n::text("topic_placeholder")),
                single_line: false,
                enabled: !creating_now,
                ..Default::default()
            },
        ),
        Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width(),
                shape_radius: Dp(12.0),
                color: th.surface_container_low,
                ..Default::default()
            },
            || {
                Row(Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    Icon(if public {
                        Symbols::public
                    } else {
                        Symbols::lock_filled
                    })
                    .size(Sp(24.0))
                    .color(th.on_surface_variant),
                    Box(Modifier::new().width(Dp(12.0))),
                    Column(Modifier::new().weight(1.0)).child((
                        Text(l10n::text(if public {
                            "public_space"
                        } else {
                            "private_space"
                        }))
                        .type_style(th.typography.title_small)
                        .font_weight(FontWeight::MEDIUM),
                        Text(l10n::text(if public {
                            "anyone_can_find_and_join"
                        } else {
                            "only_invited_users_can_join"
                        }))
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant),
                    )),
                    Switch(
                        public,
                        {
                            let f = create_public.clone();
                            move |v| f.set(v)
                        },
                        SwitchConfig {
                            enabled: !creating_now,
                            ..Default::default()
                        },
                    ),
                ))
            },
        ),
        Text(l10n::text("invite_users_optional"))
            .type_style(th.typography.title_small)
            .font_weight(FontWeight::MEDIUM),
        Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            Box(Modifier::new().weight(1.0).min_width(Dp(0.0))).child(OutlinedTextField(
                Modifier::new().fill_max_width(),
                invitee_text.clone(),
                {
                    let f = invitee_input.clone();
                    move |v| f.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("user_placeholder")),
                    single_line: true,
                    enabled: !creating_now,
                    keyboard_options: repose_core::KeyboardOptions {
                        ime_action: repose_core::ImeAction::Done,
                        ..repose_core::KeyboardOptions::DEFAULT
                    },
                    on_submit: Some(add_invitee.clone()),
                    ..Default::default()
                },
            )),
            IconButton(
                Icon(Symbols::add).size(Sp(24.0)),
                {
                    let add = add_invitee.clone();
                    let input = invitee_input.clone();
                    move || add(input.get())
                },
                IconButtonConfig {
                    enabled: invitee_valid && !creating_now,
                    ..Default::default()
                },
            ),
        )),
    ];
    if !invitee_chips.is_empty() {
        sheet_children.push(
            FlowRow(
                Modifier::new()
                    .fill_max_width()
                    .gap(Dp(8.0))
                    .row_gap(Dp(8.0)),
                Default::default(),
            )
            .with_children(invitee_chips),
        );
    }
    sheet_children.push(Box(Modifier::new().weight(1.0)));
    sheet_children.push(Button(
        Modifier::new().fill_max_width().height(Dp(56.0)),
        {
            let confirm = confirm_create.clone();
            move || confirm()
        },
        ButtonConfig {
            enabled: !creating_now && !create_name.get().trim().is_empty(),
            shape_radius: Dp(16.0),
            height: Dp(56.0),
            ..Default::default()
        },
        move || {
            if creating_now {
                CircularWavyProgressIndicator(
                    None,
                    CircularWavyProgressIndicatorConfig {
                        size: Dp(24.0),
                        color: th.on_primary,
                        ..Default::default()
                    },
                )
            } else {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::add).size(Sp(24.0)),
                    Text(l10n::text("create_space")).font_weight(FontWeight::MEDIUM),
                ))
            }
        },
    ));
    let sheet_content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp(16.0),
                bottom: Dp(48.0),
            })
            .gap(Dp(16.0)),
    )
    .with_children(sheet_children);
    let sheet_view = ModalBottomSheet(
        create_sheet.clone(),
        Modifier::new(),
        if create_sheet.is_visible() {
            sheet_content
        } else {
            Box(Modifier::new())
        },
        Default::default(),
    );
    stacked(frame, sheet_view)
}

fn space_card(store: &Store, space: &sages_core::SpaceInfo, open: impl Fn() + 'static) -> View {
    let unread = store.space_unread.get().get(&space.room_id).cloned();
    let has_unread = unread
        .as_ref()
        .is_some_and(|entry| entry.unread_messages > 0 || entry.unread_notifications > 0);
    let highlighted = unread
        .as_ref()
        .is_some_and(|entry| entry.unread_notifications > 0);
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
            .type_style(th.typography.title_medium)
            .font_weight(if has_unread {
                FontWeight::BOLD
            } else {
                FontWeight::MEDIUM
            })
            .max_lines(1)
            .overflow_ellipsize()
            .modifier(Modifier::new().weight_with_fill(1.0, false)),
    ];
    if space.is_encrypted {
        heading.push(Icon(Symbols::lock_filled).size(Sp(16.0)).color(th.primary));
    }
    if space.is_public {
        heading.push(Icon(Symbols::public).size(Sp(16.0)).color(th.tertiary));
    }
    let mut details = vec![
        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).with_children(heading),
    ];
    if let Some(html) = space
        .topic_html
        .as_ref()
        .filter(|html| !html.trim().is_empty())
    {
        details.push(
            AnnotatedText(crate::components::formatted_body::parse_formatted_body(
                &crate::components::message::body_request(html, th.surface, th.on_surface_variant),
            ))
            .type_style(th.typography.body_small)
            .color(th.on_surface_variant)
            .max_lines(2)
            .overflow_ellipsize(),
        );
    } else if let Some(topic) = space
        .topic
        .as_ref()
        .filter(|topic| !topic.trim().is_empty())
    {
        details.push(
            Text(topic.clone())
                .type_style(th.typography.body_small)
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
        .type_style(th.typography.label_small)
        .color(th.on_surface_variant)
        .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
            top: Dp(4.0),
            ..Default::default()
        })),
    );
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width().clickable().on_click(open),
            shape_radius: th.shapes.medium,
            color: th.surface_container_low,
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .align_items(AlignItems::CENTER))
            .child((
                {
                    let pic = picture.clone();
                    if has_unread {
                        let entry = unread.clone().expect("unread entry");
                        let show_count =
                            highlighted || store.settings.get().show_silent_unread_count;
                        let badge = if show_count {
                            let count = if highlighted {
                                entry.unread_notifications
                            } else {
                                entry.unread_messages
                            };
                            crate::components::core::unread_badge_count(count)
                        } else {
                            crate::components::core::silent_unread_dot()
                        };
                        ZStack(Modifier::new().size(Dp(56.0), Dp(56.0))).child((
                            pic,
                            Box(Modifier::new()
                                .absolute()
                                .offset_right(Dp(-4.0))
                                .offset_top(Dp(-4.0)))
                            .child(badge),
                        ))
                    } else {
                        pic
                    }
                },
                Box(Modifier::new().width(Dp(16.0))),
                Column(Modifier::new().weight(1.0)).with_children(details.clone()),
                Icon(Symbols::chevron_right)
                    .size(Sp(24.0))
                    .color(th.on_surface_variant),
            ))
        },
    )
}
