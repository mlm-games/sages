use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    ButtonConfig, CircularProgressIndicator, CircularProgressIndicatorConfig, IconButton,
    IconButtonConfig, ListItem, ListItemConfig, Scaffold, ScaffoldConfig, Switch, SwitchConfig,
    TextButton, TopAppBar, TopAppBarConfig,
};
use repose_ui::*;

use sages_core::FfiRoomNotificationMode;

use crate::components::core::pad_hv;
use crate::l10n;
use crate::store::{Command, NOTIFICATION_TOGGLES, Store};
use crate::symbols::Symbols;
use crate::theme;

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn mode_label(mode: FfiRoomNotificationMode) -> String {
    match mode {
        FfiRoomNotificationMode::AllMessages => l10n::text("all_messages"),
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => {
            l10n::text("mentions_and_keywords_only")
        }
        FfiRoomNotificationMode::Mute => l10n::text("mute"),
    }
}

fn cycle_mode(mode: FfiRoomNotificationMode) -> FfiRoomNotificationMode {
    match mode {
        FfiRoomNotificationMode::AllMessages => FfiRoomNotificationMode::MentionsAndKeywordsOnly,
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => FfiRoomNotificationMode::Mute,
        FfiRoomNotificationMode::Mute => FfiRoomNotificationMode::AllMessages,
    }
}

fn section_title(text: String) -> View {
    let th = theme();
    Text(text)
        .size(th.typography.title_medium)
        .font_weight(FontWeight::MEDIUM)
        .modifier(Modifier::new().padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM)))
}

fn divider() -> View {
    Box(Modifier::new().fill_max_width().height(Dp(16.0)))
}

fn mode_row(title: String, mode: FfiRoomNotificationMode, on_cycle: Rc<dyn Fn()>) -> View {
    let label = mode_label(mode.clone());
    let trailing = TextButton(
        Modifier::new(),
        move || on_cycle(),
        ButtonConfig::default(),
        move || Text(label.clone()),
    );
    ListItem(
        title,
        None,
        None,
        None,
        Some(trailing),
        None,
        None,
        ListItemConfig::default(),
    )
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

    let mut rows: Vec<View> = Vec::new();
    rows.push(section_title(l10n::text("server_backed_rules")));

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
        let switch = Switch(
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
            SwitchConfig::default(),
        );
        rows.push(ListItem(
            l10n::text(toggle.label_key),
            Some(l10n::text(toggle.description_key)),
            None,
            None,
            Some(switch),
            None,
            None,
            ListItemConfig::default(),
        ));
        if toggle.id == "room_mentions" {
            let reaction_store = store.clone();
            let reaction_switch = Switch(
                store.reaction_notifications.get(),
                move |value| {
                    let _ = reaction_store
                        .commands
                        .send(Command::SetReactionNotifications { enabled: value });
                },
                SwitchConfig::default(),
            );
            rows.push(ListItem(
                l10n::text("reactions"),
                Some(l10n::text("emoji_reactions_to_messages")),
                None,
                None,
                Some(reaction_switch),
                None,
                None,
                ListItemConfig::default(),
            ));
        }
    }

    rows.push(divider());
    rows.push(section_title(l10n::text("default_room_behavior")));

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
        let current = defaults[*slot].clone();
        let slot_for_cycle = *slot;
        let on_cycle: Rc<dyn Fn()> = Rc::new(move || {
            let mode_now = mode_store.notification_defaults.get()[slot_for_cycle].clone();
            let next = cycle_mode(mode_now);
            let _ = mode_store
                .commands
                .send(Command::SetDefaultNotificationMode {
                    is_encrypted,
                    is_one_to_one: is_dm,
                    mode: next,
                });
        });
        rows.push(mode_row(l10n::text(key), current, on_cycle));
    }

    rows.push(divider());
    rows.push(section_title(l10n::text("notification_keywords")));
    rows.push(
        Text(l10n::text("notification_keywords_description"))
            .size(th.typography.body_medium)
            .color(th.on_surface_variant)
            .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp::ZERO))),
    );
    let keyword = remember_with_key("notification:keyword", || signal(String::new()));
    let input = super::layout::field("keyword", &keyword);
    let add = store.clone();
    let enabled = !keyword.get().trim().is_empty();
    rows.push(
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            Box(Modifier::new().weight(1.0)).child(input),
            super::layout::button(l10n::text("add"), enabled, move || {
                let _ = add.commands.send(Command::AddNotificationKeyword {
                    keyword: keyword.get().trim().to_owned(),
                });
                keyword.set(String::new());
            }),
        )),
    );
    if keywords.is_empty() {
        rows.push(
            Text(l10n::text("notification_keywords_empty"))
                .size(th.typography.body_medium)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(4.0)))),
        );
    } else {
        for keyword in keywords.iter() {
            let remove_store = store.clone();
            let key = keyword.clone();
            let on_remove: Rc<dyn Fn()> = Rc::new(move || {
                let _ = remove_store
                    .commands
                    .send(Command::RemoveNotificationKeyword {
                        keyword: key.clone(),
                    });
            });
            rows.push(ListItem(
                keyword.clone(),
                None,
                None,
                None,
                Some(IconButton(
                    Icon(Symbols::delete)
                        .size(Sp(20.0))
                        .color(th.on_surface_variant),
                    move || on_remove(),
                    IconButtonConfig::default(),
                )),
                None,
                None,
                ListItemConfig::default(),
            ));
        }
    }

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
        super::layout::scrolling("notifications:rules", super::layout::rows(rows))
    };

    Scaffold(
        move |padding: PaddingValues| {
            Box(Modifier::new().fill_max_size().padding_values(padding)).child(body.clone())
        },
        ScaffoldConfig {
            modifier: Modifier::new().fill_max_size(),
            top_bar: Some(bar),
            ..Default::default()
        },
    )
}
