use std::cell::{Cell, RefCell};
use std::rc::Rc;

use repose_core::FontWeight;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    Button, Checkbox, CheckboxConfig, CircularProgressIndicator, CircularProgressIndicatorConfig,
    IconButton, IconButtonConfig, InputChip, ModalBottomSheet, OutlinedTextField,
    OutlinedTextFieldConfig, SheetState, Switch, SwitchConfig, TextButton, chip_group_flow,
};
use repose_ui::anim_ext::{AnimatedVisibility, AnimatedVisibilityConfig};
use repose_ui::*;

use crate::components::core::pad_hv;
use crate::components::sheets::action_list_item;
use crate::l10n;
use crate::store::{AliasCheckState, Store, slugify, slugify_input};
use crate::symbols::Symbols;
use crate::theme;

pub fn start_chat_sheet(store: Rc<Store>, state: Rc<SheetState>) -> View {
    let th = theme();
    let my_user_id = store.active_user_id();
    let title = Text(l10n::text("start_chat"))
        .type_style(th.typography.title_large)
        .font_weight(FontWeight::NORMAL);

    let new_room_store = store.clone();
    let new_room: Rc<dyn Fn()> = Rc::new(move || {
        new_room_store.start_chat_open.set(false);
        new_room_store.create_room_error.set(None);
        new_room_store.create_room_open.set(true);
    });
    let discover_store = store.clone();
    let discover: Rc<dyn Fn()> = Rc::new(move || {
        discover_store.start_chat_open.set(false);
        discover_store.push_route(crate::store::Route::Discover);
    });
    let invite: Rc<dyn Fn()> = {
        let store = store.clone();
        let user_id = my_user_id.clone();
        Rc::new(move || {
            let Some(user_id) = user_id.clone() else {
                return;
            };
            let link = format!("https://matrix.to/#/{user_id}");
            match crate::platform::clipboard_write(&link) {
                Ok(()) => crate::app::show_snackbar(l10n::text("copied_to_clipboard")),
                Err(e) => {
                    log::warn!("clipboard copy failed: {e}");
                    crate::app::show_snackbar(l10n::text("share_failed"));
                }
            }
        })
    };

    let mut items: Vec<View> = vec![
        action_list_item(
            Symbols::add,
            l10n::text("new_room"),
            Some(l10n::text("create_room_desc")),
            new_room,
            true,
        ),
        action_list_item(
            Symbols::search,
            l10n::text("discover"),
            Some(l10n::text("search_users_or_rooms")),
            discover,
            true,
        ),
    ];
    if let Some(user_id) = my_user_id {
        items.push(action_list_item(
            Symbols::share,
            l10n::text("invite_to_chat_on_matrix"),
            Some(user_id),
            invite,
            true,
        ));
    }

    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM)),
    )
    .with_children({
        let mut children = vec![title, Box(Modifier::new().height(theme::spacing::MD))];
        children.extend(items);
        children.push(Box(Modifier::new().height(theme::spacing::SM)));
        children
    });

    let content = super::sheets::scroll_sheet_content(&state, content);
    ModalBottomSheet(
        state,
        Modifier::new(),
        content,
        repose_material::material3::BottomSheetConfig::default(),
    )
}

pub fn create_room_sheet(
    store: Rc<Store>,
    state: Rc<SheetState>,
    space_id: Option<String>,
) -> View {
    let th = theme();
    let alias_check = store.alias_check.get();
    let error = store.create_room_error.get();
    let is_busy = store.create_room_busy.get();
    let server_domain = store
        .active_user_id()
        .and_then(|u| u.split(':').nth(1).map(str::to_string))
        .unwrap_or_default();

    let name = remember_with_key("create_room_name", || signal(String::new()));
    let topic = remember_with_key("create_room_topic", || signal(String::new()));
    let is_public = remember_with_key("create_room_public", || signal(false));
    let room_alias = remember_with_key("create_room_alias", || signal(String::new()));
    let invitee_input = remember_with_key("create_room_invitee", || signal(String::new()));
    let invitees = remember_with_key("create_room_invitees", || signal(Vec::<String>::new()));
    let was_open = remember_with_key("create_room_was_open", || Cell::new(false));
    let open_now = state.is_visible();
    if open_now && !was_open.replace(true) {
        name.set(String::new());
        topic.set(String::new());
        is_public.set(false);
        room_alias.set(String::new());
        invitee_input.set(String::new());
        invitees.set(Vec::new());
    } else if !open_now {
        was_open.set(false);
    }

    let name_text = name.get();
    let topic_text = topic.get();
    let public = is_public.get();
    let alias = room_alias.get();
    let invitee_text = invitee_input.get();
    let invitee_list = invitees.get();
    let can_add_invitee =
        is_matrix_user_id(&invitee_text) && !invitee_list.iter().any(|i| i == invitee_text.trim());
    let can_create = !is_busy
        && (!name_text.trim().is_empty() || public)
        && (!public || (!alias.is_empty() && matches!(alias_check, AliasCheckState::Available)));

    let title = Text(l10n::text("new_room_action")).type_style(th.typography.title_medium);

    let name_error = public && name_text.trim().is_empty();
    let topic_focus = remember(FocusRequester::new);
    let invitee_focus = remember(FocusRequester::new);
    let name_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        name_text.clone(),
        {
            let name = name.clone();
            let is_public = is_public.clone();
            let room_alias = room_alias.clone();
            move |v: String| {
                if is_public.get() && room_alias.get().is_empty() && !v.trim().is_empty() {
                    room_alias.set(slugify(&v));
                }
                name.set(v);
            }
        },
        OutlinedTextFieldConfig {
            label: Some(l10n::text("name")),
            keyboard_options: repose_core::KeyboardOptions {
                ime_action: repose_core::ImeAction::Next,
                ..repose_core::KeyboardOptions::DEFAULT
            },
            keyboard_actions: Some(super::core::next_field(topic_focus.clone())),
            single_line: true,
            is_error: name_error,
            supporting_text: name_error
                .then(|| l10n::text("room_name_is_required_for_public_rooms")),
            ..Default::default()
        },
    );

    let topic_field = OutlinedTextField(
        Modifier::new()
            .fill_max_width()
            .focus_requester(topic_focus.as_ref().clone()),
        topic_text,
        {
            let topic = topic.clone();
            move |v: String| topic.set(v)
        },
        OutlinedTextFieldConfig {
            label: Some(l10n::text("topic_optional")),
            ..Default::default()
        },
    );

    let public_row = Row(Modifier::new()
        .fill_max_width()
        .gap(theme::spacing::SM)
        .align_items(AlignItems::CENTER))
    .child((
        Switch(
            public,
            {
                let is_public = is_public.clone();
                let room_alias = room_alias.clone();
                let name = name.clone();
                let store = store.clone();
                move |checked| {
                    is_public.set(checked);
                    if checked {
                        if room_alias.get().is_empty() {
                            let slug = slugify(&name.get());
                            if !slug.is_empty() {
                                room_alias.set(slug);
                            }
                        }
                        let current = room_alias.get();
                        if !current.is_empty() {
                            store.check_alias(&current);
                        }
                    } else {
                        room_alias.set(String::new());
                        store.alias_check.set(AliasCheckState::Unknown);
                    }
                }
            },
            SwitchConfig::default(),
        ),
        Text(l10n::text("make_this_room_public"))
            .type_style(th.typography.body_medium)
            .modifier(Modifier::new().flex_shrink(1.0).min_width(Dp(0.0))),
    ));

    let alias_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        alias.clone(),
        {
            let room_alias = room_alias.clone();
            let store = store.clone();
            move |v: String| {
                let slug = slugify_input(&v);
                room_alias.set(slug.clone());
                store.check_alias(&slug);
            }
        },
        OutlinedTextFieldConfig {
            label: Some(l10n::text("room_address")),
            keyboard_options: repose_core::KeyboardOptions {
                ime_action: repose_core::ImeAction::Next,
                ..repose_core::KeyboardOptions::DEFAULT
            },
            keyboard_actions: Some(super::core::next_field(invitee_focus.clone())),
            single_line: true,
            is_error: matches!(
                alias_check,
                AliasCheckState::Taken | AliasCheckState::Invalid
            ),
            prefix: Some("#".to_string()),
            suffix: if server_domain.is_empty() {
                None
            } else {
                Some(format!(":{server_domain}"))
            },
            supporting_text: match alias_check {
                AliasCheckState::Unknown => None,
                AliasCheckState::Checking => Some(l10n::text("checking_availability")),
                AliasCheckState::Available => Some(l10n::text("this_address_is_available")),
                AliasCheckState::Taken => Some(l10n::text("this_address_is_already_in_use")),
                AliasCheckState::Invalid => Some(l10n::text("invalid_characters_in_address")),
            },
            trailing_icon: match alias_check {
                AliasCheckState::Checking => Some(CircularProgressIndicator(
                    None,
                    CircularProgressIndicatorConfig {
                        modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                        stroke_width: Dp(2.0),
                        ..Default::default()
                    },
                )),
                AliasCheckState::Available => {
                    Some(Icon(Symbols::check).size(Sp(20.0)).color(th.primary))
                }
                AliasCheckState::Taken | AliasCheckState::Invalid => {
                    Some(Icon(Symbols::warning).size(Sp(20.0)).color(th.error))
                }
                AliasCheckState::Unknown => None,
            },
            ..Default::default()
        },
    );
    let alias_shown = remember_with_key("create_room_alias_shown", || RefCell::new(None::<View>));
    if public {
        *alias_shown.borrow_mut() = Some(alias_field.clone());
    }
    let alias_last = alias_shown.borrow().clone();
    let alias_children: Vec<View> = match alias_last {
        Some(view) => vec![AnimatedVisibility(
            public,
            view,
            AnimatedVisibilityConfig::with_key("create_room_alias"),
        )],
        None => vec![],
    };

    let invitee_add = {
        let invitees = invitees.clone();
        let invitee_input = invitee_input.clone();
        let enabled = can_add_invitee;
        IconButton(
            Icon(Symbols::add).size(Sp(24.0)),
            move || {
                if !enabled {
                    return;
                }
                let v = invitee_input.get().trim().to_string();
                if is_matrix_user_id(&v) {
                    let mut list = invitees.get();
                    if !list.contains(&v) {
                        list.push(v);
                        invitees.set(list);
                    }
                    invitee_input.set(String::new());
                }
            },
            repose_material::material3::IconButtonConfig {
                enabled,
                ..Default::default()
            },
        )
    };
    let invitee_row = Row(Modifier::new()
        .fill_max_width()
        .gap(theme::spacing::SM)
        .align_items(AlignItems::CENTER))
    .child((
        Box(Modifier::new().flex_grow(1.0).min_width(Dp(0.0))).child(OutlinedTextField(
            Modifier::new()
                .fill_max_width()
                .focus_requester(invitee_focus.as_ref().clone()),
            invitee_text,
            {
                let invitee_input = invitee_input.clone();
                move |v: String| invitee_input.set(v)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("at_user_server_optional")),
                keyboard_options: repose_core::KeyboardOptions {
                    ime_action: repose_core::ImeAction::Done,
                    ..repose_core::KeyboardOptions::DEFAULT
                },
                keyboard_actions: Some(super::core::finish_editing()),
                single_line: true,
                ..Default::default()
            },
        )),
        invitee_add,
    ));

    let mut invitee_chips: Vec<View> = Vec::new();
    for invitee in invitee_list.iter() {
        let invitee_clone = invitee.clone();
        let invitees_clone = invitees.clone();
        invitee_chips.push(InputChip(
            false,
            || {},
            Text(invitee.clone()),
            None,
            None,
            Some(IconButton(
                Icon(Symbols::close).size(Sp(14.0)),
                move || {
                    let mut list = invitees_clone.get();
                    list.retain(|x| x != &invitee_clone);
                    invitees_clone.set(list);
                },
                repose_material::material3::IconButtonConfig {
                    modifier: Modifier::new().size(Dp(18.0), Dp(18.0)),
                    ..Default::default()
                },
            )),
            repose_material::material3::ChipConfig::default(),
        ));
    }

    let mut form_children: Vec<View> = vec![title, name_field, topic_field, public_row];
    form_children.extend(alias_children);
    form_children.push(invitee_row);
    if !invitee_chips.is_empty() {
        form_children.push(chip_group_flow(
            Modifier::new().fill_max_width(),
            invitee_chips,
        ));
    }
    if let Some(error) = error {
        form_children.push(
            Text(error)
                .type_style(th.typography.body_small)
                .color(th.error),
        );
    }

    let form = Column(Modifier::new().fill_max_width().gap(theme::spacing::MD))
        .with_children(form_children);

    let cancel_store = store.clone();
    let actions = Row(Modifier::new()
        .fill_max_width()
        .justify_content(JustifyContent::END)
        .gap(theme::spacing::SM))
    .child((
        TextButton(
            Modifier::new(),
            {
                let cancel_store = cancel_store.clone();
                move || {
                    if !cancel_store.create_room_busy.get() {
                        cancel_store.create_room_open.set(false);
                    }
                }
            },
            repose_material::material3::ButtonConfig {
                enabled: !is_busy,
                ..Default::default()
            },
            || Text(l10n::text("cancel")),
        ),
        Button(
            Modifier::new(),
            {
                let store = store.clone();
                let name = name.clone();
                let topic = topic.clone();
                let invitees = invitees.clone();
                let is_public = is_public.clone();
                let room_alias = room_alias.clone();
                move || {
                    let n = name.get().trim().to_string();
                    let t = topic.get().trim().to_string();
                    let a = room_alias.get().trim().to_string();
                    store.create_room(
                        if n.is_empty() { None } else { Some(n) },
                        if t.is_empty() { None } else { Some(t) },
                        invitees.get(),
                        is_public.get(),
                        if a.is_empty() { None } else { Some(a) },
                        space_id.clone(),
                    );
                }
            },
            repose_material::material3::ButtonConfig {
                enabled: can_create,
                ..Default::default()
            },
            move || {
                if is_busy {
                    Row(Modifier::new()
                        .gap(theme::spacing::SM)
                        .align_items(AlignItems::CENTER))
                    .child((
                        CircularProgressIndicator(
                            None,
                            CircularProgressIndicatorConfig {
                                modifier: Modifier::new().size(Dp(16.0), Dp(16.0)),
                                stroke_width: Dp(2.0),
                                color: theme().on_primary,
                                ..Default::default()
                            },
                        ),
                        Text(l10n::text("create")),
                    ))
                } else {
                    Text(l10n::text("create"))
                }
            },
        ),
    ));

    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding(theme::spacing::LG)
            .gap(theme::spacing::MD),
    )
    .child((form, actions));

    let content = super::sheets::scroll_sheet_content(&state, content);
    ModalBottomSheet(
        state,
        Modifier::new(),
        content,
        repose_material::material3::BottomSheetConfig::default(),
    )
}

fn is_matrix_user_id(value: &str) -> bool {
    let id = value.trim();
    if id.len() < 4 || !id.starts_with('@') {
        return false;
    }
    if id.chars().any(char::is_whitespace) {
        return false;
    }
    match id.find(':') {
        Some(colon) => colon > 1 && colon != id.len() - 1,
        None => false,
    }
}
