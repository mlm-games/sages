use std::rc::Rc;

use mages_core::{FfiPushRule, FfiPushRuleKind, FfiStoreSizes};
use repose_core::FontWeight;
use repose_core::prelude::*;
use repose_material::material3::{
    ListItem, ListItemConfig, MenuState, SwitchConfig, SwitchIndicator, TextButton,
};
use repose_ui::*;

use crate::components::core::pad_hv;
use crate::l10n;
use crate::request::Request;
use crate::screens::layout::{screen_page, toolbar};
use crate::store::{Command, Store};
use crate::theme;

fn section(title: String) -> View {
    Text(title)
        .size(theme().typography.title_medium)
        .color(theme().primary)
        .font_weight(FontWeight::MEDIUM)
        .modifier(Modifier::new().padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM)))
}

fn copy_row(title: String, value: String) -> View {
    ListItem(
        title,
        Some(value.clone()),
        None,
        None,
        None,
        Some(Rc::new(move || {
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.set_text(value.clone());
            }
        })),
        None,
        ListItemConfig::default(),
    )
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.0} {}", UNITS[unit])
}

fn store_sizes_label(sizes: &FfiStoreSizes) -> String {
    let value = |name: &str, size: Option<u64>| {
        format!(
            "{name} {}",
            size.map(format_bytes).unwrap_or_else(|| "—".to_owned())
        )
    };
    [
        value("state", sizes.state_store_bytes),
        value("events", sizes.event_cache_store_bytes),
        value("media", sizes.media_store_bytes),
        value("crypto", sizes.crypto_store_bytes),
    ]
    .join(" · ")
}

pub fn developer_tools_screen(store: Rc<Store>) -> View {
    let bar = toolbar(&store, l10n::text("developer_tools_title"), Vec::new());
    let settings = store.settings.get();
    let push_rules = remember_with_key("devtools:push-rules", Request::<Vec<FfiPushRule>>::new);
    let sizes = remember_with_key("devtools:store-sizes", Request::<FfiStoreSizes>::new);
    let device = remember_with_key("devtools:device-id", Request::<String>::new);
    let optimize = remember_with_key("devtools:optimize", Request::<()>::new);
    let clear_index = remember_with_key("devtools:clear-index", Request::<()>::new);
    if !push_rules.pending() && push_rules.value().is_none() {
        push_rules.start(&store, |core| async move { core.push_rules().await });
    }
    if !sizes.pending() && sizes.value().is_none() {
        sizes.start(&store, |core| async move { core.store_sizes().await });
    }
    if !device.pending() && device.value().is_none() {
        device.start(&store, |core| async move {
            Ok(core
                .sdk
                .device_id()
                .map(|id| id.to_string())
                .unwrap_or_default())
        });
    }
    if let Some(Err(error)) = optimize.take() {
        crate::app::show_snackbar(error);
    }
    if let Some(Err(error)) = clear_index.take() {
        crate::app::show_snackbar(error);
    }

    let mut rows = Vec::new();
    rows.push(section(l10n::text("developer_tools_preferences")));
    rows.push(ListItem(
        l10n::text("setting_developer_mode"),
        Some(l10n::text("setting_developer_mode_description")),
        None,
        None,
        Some(SwitchIndicator(
            settings.developer_mode,
            SwitchConfig::default(),
        )),
        Some({
            let store = store.clone();
            Rc::new(move || {
                store
                    .update_settings(|settings| settings.developer_mode = !settings.developer_mode);
            })
        }),
        None,
        ListItemConfig::default(),
    ));
    let levels = ["Verbose", "Debug", "Info", "Warn", "Error", "Assert"];
    let level = levels[settings.developer_log_level as usize % levels.len()].to_owned();
    let log_menu = remember_with_key("devtools:log-level", MenuState::new);
    let mut level_rows = Vec::new();
    for (index, label) in levels.iter().enumerate() {
        let store = store.clone();
        level_rows.push(repose_material::material3::DropdownMenuEntry::Item(
            repose_material::material3::DropdownMenuItem::new(*label, move || {
                store.update_settings(|settings| settings.developer_log_level = index as f64);
            }),
        ));
    }
    rows.push(repose_material::material3::DropdownMenu(
        log_menu.clone(),
        Modifier::new(),
        ListItem(
            l10n::text("developer_tools_log_level"),
            Some(level),
            None,
            None,
            Some(TextButton(
                Modifier::new(),
                move || log_menu.open(),
                Default::default(),
                || Text(l10n::text("developer_tools_change")),
            )),
            None,
            None,
            ListItemConfig::default(),
        ),
        level_rows,
        Default::default(),
    ));

    rows.push(section(l10n::text("developer_tools_trace_logs")));
    rows.push(ListItem(
        l10n::text("developer_tools_trace_logs"),
        None,
        None,
        None,
        Some(SwitchIndicator(
            settings.developer_trace_log_packs,
            SwitchConfig::default(),
        )),
        Some({
            let store = store.clone();
            Rc::new(move || {
                store.update_settings(|settings| {
                    settings.developer_trace_log_packs = !settings.developer_trace_log_packs;
                });
            })
        }),
        None,
        ListItemConfig::default(),
    ));

    rows.push(section(l10n::text("developer_tools_session")));
    let user = store.active_user_id().unwrap_or_default();
    if !user.is_empty() {
        rows.push(copy_row(l10n::text("user_id"), user));
    }
    if let Some(Ok(id)) = device.value().as_ref()
        && !id.is_empty()
    {
        rows.push(copy_row(
            l10n::text("developer_tools_device_id"),
            (**id).clone(),
        ));
    }
    let homeserver = store.homeserver.get();
    if !homeserver.trim().is_empty() {
        rows.push(copy_row(l10n::text("homeserver"), homeserver));
    }

    rows.push(section(l10n::text("developer_tools_build")));
    rows.push(ListItem(
        l10n::text_with("about_version", &[env!("CARGO_PKG_VERSION")]),
        Some(l10n::text_with(
            "developer_tools_platform",
            &[std::env::consts::OS],
        )),
        None,
        None,
        None,
        None,
        None,
        ListItemConfig::default(),
    ));
    rows.push(copy_row(
        l10n::text("developer_tools_git_sha"),
        option_env!("GIT_SHA").unwrap_or("unknown").to_owned(),
    ));
    rows.push(copy_row(
        l10n::text("developer_tools_git_branch"),
        option_env!("GIT_BRANCH").unwrap_or("unknown").to_owned(),
    ));

    rows.push(section(l10n::text("developer_tools_cache")));
    let sizes = sizes
        .value()
        .and_then(Result::ok)
        .map(|sizes| store_sizes_label(&sizes))
        .unwrap_or_else(|| "—".to_owned());
    rows.push(ListItem(
        l10n::text("developer_tools_store_sizes"),
        Some(sizes),
        None,
        None,
        None,
        None,
        None,
        ListItemConfig::default(),
    ));
    rows.push(ListItem(
        l10n::text("developer_tools_vacuum"),
        None,
        None,
        None,
        None,
        Some({
            let (store, optimize) = (store.clone(), optimize.clone());
            Rc::new(move || {
                if !optimize.pending() {
                    optimize.start(&store, |core| async move { core.optimize_stores().await });
                }
            })
        }),
        None,
        ListItemConfig::default(),
    ));
    rows.push(ListItem(
        l10n::text("clear_search_index"),
        None,
        None,
        None,
        None,
        Some({
            let (store, clear_index) = (store.clone(), clear_index.clone());
            Rc::new(move || {
                if !clear_index.pending() {
                    clear_index.start(
                        &store,
                        |core| async move { core.rebuild_search_index().await },
                    );
                }
            })
        }),
        None,
        ListItemConfig::default(),
    ));

    let rules = push_rules.value().and_then(Result::ok).unwrap_or_default();
    if !rules.is_empty() {
        rows.push(section(l10n::text("developer_tools_push_rules")));
        for rule in rules.iter() {
            let (kind, rule_id, enabled) = (rule.kind.clone(), rule.rule_id.clone(), rule.enabled);
            rows.push(ListItem(
                rule_id.clone(),
                Some(format!("{kind:?} · {}", rule.actions.join(", "))),
                None,
                None,
                Some(SwitchIndicator(enabled, SwitchConfig::default())),
                Some({
                    let store = store.clone();
                    Rc::new(move || {
                        let _ = store.commands.send(Command::SetPushRuleEnabled {
                            kind: kind.clone(),
                            rule_id: rule_id.clone(),
                            enabled: !enabled,
                        });
                    })
                }),
                None,
                ListItemConfig::default(),
            ));
        }
    }

    rows.push(section(l10n::text("developer_tools_push_history")));
    rows.push(ListItem(
        l10n::text("developer_tools_no_push_history"),
        None,
        None,
        None,
        None,
        None,
        None,
        ListItemConfig::default(),
    ));

    rows.push(section(l10n::text("developer_tools_crash")));
    rows.push(ListItem(
        l10n::text("developer_tools_crash"),
        None,
        None,
        None,
        None,
        Some(Rc::new(|| panic!("Developer tools crash requested"))),
        None,
        ListItemConfig::default(),
    ));
    screen_page(
        bar,
        Column(Modifier::new().fill_max_size()).with_children(rows),
        None,
    )
}
