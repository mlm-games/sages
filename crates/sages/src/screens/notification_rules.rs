use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    AlertDialog, AlertDialogConfig, ButtonConfig, CircularProgressIndicator,
    CircularProgressIndicatorConfig, DialogState, DropdownMenu, DropdownMenuEntry,
    DropdownMenuItem, IconButton, IconButtonConfig, MenuState, Scaffold, ScaffoldConfig, Switch,
    SwitchConfig, TextButton, TopAppBar, TopAppBarConfig,
};
use repose_ui::*;

use sages_core::FfiRoomNotificationMode;

use crate::l10n;
use crate::store::{Command, NOTIFICATION_TOGGLES, Store};
use crate::symbols::Symbols;
use crate::theme;

fn mode_label(mode: FfiRoomNotificationMode) -> String {
    match mode {
        FfiRoomNotificationMode::AllMessages => l10n::text("all_messages"),
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => l10n::text("mentions_only"),
        FfiRoomNotificationMode::Mute => l10n::text("muted"),
    }
}

fn section_header(text: String, spacer: bool) -> View {
    let th = theme();
    let mut children: Vec<View> = Vec::new();
    if spacer {
        children.push(Box(Modifier::new().height(Dp(16.0))));
    }
    children.push(
        Text(text)
            .size(th.typography.title_medium)
            .font_weight(FontWeight::MEDIUM)
            .modifier(Modifier::new().padding_values(PaddingValues {
                top: Dp(8.0),
                bottom: Dp(8.0),
                ..PaddingValues::default()
            })),
    );
    Column(Modifier::new().fill_max_width()).with_children(children)
}

fn switch_row(
    title: String,
    subtitle: String,
    checked: bool,
    on_change: impl Fn(bool) + 'static,
) -> View {
    let th = theme();
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            top: Dp(4.0),
            bottom: Dp(4.0),
            ..PaddingValues::default()
        })
        .justify_content(JustifyContent::SPACE_BETWEEN)
        .align_items(AlignItems::CENTER))
    .child((
        Column(Modifier::new().weight(1.0)).child((
            Text(title).size(th.typography.body_large),
            Text(subtitle)
                .size(th.typography.body_small)
                .color(th.on_surface_variant),
        )),
        Switch(checked, on_change, SwitchConfig::default()),
    ))
}

fn mode_dropdown(
    title: String,
    current: FfiRoomNotificationMode,
    menu_key: String,
    on_select: Rc<dyn Fn(FfiRoomNotificationMode)>,
) -> View {
    let th = theme();
    let menu = remember_with_key(menu_key, MenuState::new);
    let mut entries = Vec::new();
    for mode in [
        FfiRoomNotificationMode::AllMessages,
        FfiRoomNotificationMode::MentionsAndKeywordsOnly,
        FfiRoomNotificationMode::Mute,
    ] {
        let select = on_select.clone();
        entries.push(DropdownMenuEntry::Item(DropdownMenuItem::new(
            mode_label(mode.clone()),
            move || select(mode.clone()),
        )));
    }
    let open_menu = menu.clone();
    let label = mode_label(current);
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            top: Dp(8.0),
            bottom: Dp(8.0),
            ..PaddingValues::default()
        })
        .justify_content(JustifyContent::SPACE_BETWEEN)
        .align_items(AlignItems::CENTER))
    .child((
        Column(Modifier::new()).child(Text(title).size(th.typography.body_large)),
        DropdownMenu(
            menu,
            Modifier::new(),
            TextButton(
                Modifier::new(),
                move || open_menu.open(),
                ButtonConfig::default(),
                move || Text(label.clone()),
            ),
            entries,
            Default::default(),
        ),
    ))
}

pub fn notification_rules_screen(store: Rc<Store>) -> View {
    let th = theme();
    let rules = store.notification_rules.get();
    let defaults = store.notification_defaults.get();
    let keywords = store.notification_keywords.get();
    let loading = store.notification_rules_loading.get();
    let back = store.clone();

    let bar = TopAppBar(
        Text(l10n::text("setting_notification_rules")),
        None,
        Some(IconButton(
            Icon(Symbols::arrow_back).size(Sp(24.0)),
            move || back.pop_route(),
            IconButtonConfig::default(),
        )),
        vec![],
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    );

    let keyword = remember_with_key("notification:keyword", || Rc::new(signal(String::new())));
    let keyword_dialog = remember_with_key("notification:keyword-dialog", DialogState::new);
    let pending_keyword =
        remember_with_key("notification:keyword-pending", || signal(None::<String>));
    if keyword_dialog.is_visible()
        && let Some(pending) = pending_keyword.get()
        && keywords.contains(&pending)
    {
        pending_keyword.set(None);
        store.notification_keyword_add_failed.set(false);
        keyword_dialog.dismiss();
    }
    let keyword_failed = store.notification_keyword_add_failed.get();

    let mut rows: Vec<View> = Vec::new();
    rows.push(section_header(l10n::text("server_backed_rules"), false));

    for toggle in NOTIFICATION_TOGGLES {
        let enabled = rules
            .iter()
            .find(|(id, _, _)| id == toggle.id)
            .map(|(_, _, value)| *value)
            .unwrap_or(toggle.default_ui_value);
        let switch_store = store.clone();
        let primary = toggle
            .rules
            .first()
            .map(|binding| (binding.kind.clone(), binding.rule_id.to_string()));
        let on_extra = toggle.rules.iter().skip(1).cloned().collect::<Vec<_>>();
        let toggle_id = toggle.id;
        let inverted = toggle.inverted_semantics;
        rows.push(switch_row(
            l10n::text(toggle.label_key),
            l10n::text(toggle.description_key),
            enabled,
            move |value| {
                let Some((kind, rule_id)) = primary.clone() else {
                    return;
                };
                let _ = switch_store.commands.send(Command::SetPushRuleEnabled {
                    kind,
                    rule_id,
                    enabled: value != inverted,
                });
                for binding in on_extra.iter() {
                    let _ = switch_store.commands.send(Command::SetPushRuleEnabled {
                        kind: binding.kind.clone(),
                        rule_id: binding.rule_id.to_string(),
                        enabled: value != inverted,
                    });
                }
                switch_store.set_push_rule_ui(&toggle_id, value);
            },
        ));
        if toggle.id == "room_mentions" {
            let reaction_store = store.clone();
            rows.push(switch_row(
                l10n::text("reactions"),
                l10n::text("emoji_reactions_to_messages"),
                store.reaction_notifications.get(),
                move |value| {
                    let _ = reaction_store
                        .commands
                        .send(Command::SetReactionNotifications { enabled: value });
                },
            ));
        }
    }

    rows.push(section_header(l10n::text("default_room_behavior"), true));

    let dm_labels = [
        ("default_for_dms_unencrypted", 0usize),
        ("default_for_dms_encrypted", 1usize),
        ("default_for_group_rooms_unencrypted", 2usize),
        ("default_for_group_rooms_encrypted", 3usize),
    ];
    for (index, (key, slot)) in dm_labels.iter().enumerate() {
        let is_dm = index < 2;
        let is_encrypted = (index % 2) == 1;
        let mode_store = store.clone();
        rows.push(mode_dropdown(
            l10n::text(key),
            defaults[*slot].clone(),
            format!("notification-mode-menu:{slot}"),
            Rc::new(move |mode| {
                let _ = mode_store
                    .commands
                    .send(Command::SetDefaultNotificationMode {
                        is_encrypted,
                        is_one_to_one: is_dm,
                        mode,
                    });
            }),
        ));
    }

    rows.push(
        Column(Modifier::new().fill_max_width()).child((
            Box(Modifier::new().height(Dp(16.0))),
            section_header(l10n::text("notification_keywords"), false),
            Text(l10n::text("notification_keywords_description"))
                .size(th.typography.body_small)
                .color(th.on_surface_variant),
        )),
    );
    if keywords.is_empty() {
        rows.push(
            Text(l10n::text("notification_keywords_empty"))
                .size(th.typography.body_medium)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().padding_values(PaddingValues {
                    top: Dp(4.0),
                    bottom: Dp(4.0),
                    ..PaddingValues::default()
                })),
        );
    } else {
        for keyword in keywords.iter() {
            let remove_store = store.clone();
            let key = keyword.clone();
            rows.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        top: Dp(4.0),
                        bottom: Dp(4.0),
                        ..PaddingValues::default()
                    })
                    .justify_content(JustifyContent::SPACE_BETWEEN)
                    .align_items(AlignItems::CENTER))
                .child((
                    Text(keyword.clone())
                        .size(th.typography.body_large)
                        .modifier(Modifier::new().weight(1.0)),
                    IconButton(
                        Icon(Symbols::delete).size(Sp(24.0)),
                        move || {
                            let _ =
                                remove_store
                                    .commands
                                    .send(Command::RemoveNotificationKeyword {
                                        keyword: key.clone(),
                                    });
                        },
                        IconButtonConfig::default(),
                    )
                    .semantics(Semantics::new(Role::Button).with_label(l10n::text("remove"))),
                )),
            );
        }
    }

    let open_dialog = keyword_dialog.clone();
    let open_keyword = keyword.clone();
    let open_store = store.clone();
    let open_pending = pending_keyword.clone();
    rows.push(TextButton(
        Modifier::new(),
        move || {
            open_keyword.set(String::new());
            open_pending.set(None);
            open_store.notification_keyword_add_failed.set(false);
            open_dialog.show();
        },
        ButtonConfig::default(),
        || Text(l10n::text("notification_keywords_add")),
    ));

    let body: View = if loading {
        Box(Modifier::new()
            .fill_max_size()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(CircularProgressIndicator(
            None,
            CircularProgressIndicatorConfig::default(),
        ))
    } else {
        super::layout::scrolling(
            "notifications:rules",
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .gap(Dp(8.0)),
            )
            .with_children(rows),
        )
    };

    let confirm_store = store.clone();
    let confirm_keyword = keyword.clone();
    let confirm_pending = pending_keyword.clone();
    let confirm_dialog = keyword_dialog.clone();
    let dialog_body = Column(Modifier::new().fill_max_width()).child((
        super::layout::field("notification_keywords_hint", &keyword),
        if keyword_failed {
            Text(l10n::text("error"))
                .size(th.typography.body_small)
                .color(th.error)
                .modifier(Modifier::new().padding_values(PaddingValues {
                    top: Dp(4.0),
                    ..PaddingValues::default()
                }))
        } else {
            Box(Modifier::new())
        },
    ));
    let dialog = AlertDialog(
        keyword_dialog.clone(),
        Text(l10n::text("notification_keywords_add")).size(th.typography.headline_small),
        dialog_body,
        TextButton(
            Modifier::new(),
            move || {
                let value = confirm_keyword.get().trim().to_owned();
                if value.is_empty() {
                    return;
                }
                confirm_pending.set(Some(value.clone()));
                let _ = confirm_store
                    .commands
                    .send(Command::AddNotificationKeyword { keyword: value });
                let _ = &confirm_dialog;
            },
            ButtonConfig::default(),
            || Text(l10n::text("add")),
        ),
        Some(TextButton(
            Modifier::new(),
            {
                let dismiss = keyword_dialog.clone();
                move || dismiss.dismiss()
            },
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: theme().surface,
            ..Default::default()
        },
    );

    let frame = Scaffold(
        move |padding: PaddingValues| {
            Box(Modifier::new().fill_max_size().padding_values(padding)).child(body.clone())
        },
        ScaffoldConfig {
            modifier: Modifier::new().fill_max_size(),
            top_bar: Some(bar),
            ..Default::default()
        },
    );
    stacked(frame, dialog)
}

fn stacked(body: View, overlay: View) -> View {
    ZStack(Modifier::new().fill_max_size()).child((body, overlay))
}
