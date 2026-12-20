use std::cell::Cell;
use std::rc::Rc;

use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    DropdownMenu, DropdownMenuEntry, DropdownMenuItem, ListItem, ListItemConfig, MenuState, Switch,
    SwitchIndicator, TextButton,
};
use repose_ui::*;
use sages_core::{FfiPushRule, FfiStoreSizes};

use crate::l10n;
use crate::request::Request;
use crate::screens::layout::{page, platform_name, scrolling, settings_section, toolbar};
use crate::store::{Command, Store};
use crate::symbols::Symbols;
use crate::theme;

const LOG_LEVELS: [&str; 6] = ["Verbose", "Debug", "Info", "Warn", "Error", "Assert"];

const TRACE_PACKS: [(&str, &str); 10] = [
    ("event_cache", "Event Cache"),
    ("send_queue", "Send Queue"),
    ("timeline", "Timeline"),
    ("notification_client", "Notification Client"),
    ("sync_profiling", "Sync Profiling"),
    ("latest_events", "Latest Events"),
    ("sync", "Sync"),
    ("crypto", "Crypto"),
    ("sliding_sync", "Sliding Sync"),
    ("sso_login", "Sso Login"),
];

fn supporting_small() -> ListItemConfig {
    ListItemConfig {
        supporting_font_size: Some(theme().typography.body_small.font_size),
        supporting_line_height: Some(theme().typography.body_small.line_height),
        ..Default::default()
    }
}

fn copy_row(title: String, value: String) -> View {
    ListItem(
        title,
        Some(value.clone()),
        None,
        None,
        None,
        Some(Rc::new(move || {
            let _ = crate::platform::clipboard_write(&value);
        })),
        None,
        supporting_small(),
    )
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{} MB", bytes / (1024 * 1024))
    } else {
        format!("{} GB", bytes / (1024 * 1024 * 1024))
    }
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

fn trace_pack_keys(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}

pub fn developer_tools_screen(store: Rc<Store>) -> View {
    let bar = toolbar(&store, l10n::text("developer_tools_title"), Vec::new());
    let settings = store.settings.get();
    let push_rules = remember_with_key("devtools:push-rules", Request::<Vec<FfiPushRule>>::new);
    let push_attempts = remember_with_key("devtools:push-rules-attempts", || Cell::new(0u32));
    let sizes = remember_with_key("devtools:store-sizes", Request::<FfiStoreSizes>::new);
    let device = remember_with_key("devtools:device-id", Request::<String>::new);
    let optimize = remember_with_key("devtools:optimize", Request::<()>::new);
    let clear_index = remember_with_key("devtools:clear-index", Request::<()>::new);
    let revision = store.push_rules_revision.get();
    let seen_revision = remember_with_key("devtools:push-rules-revision", || Cell::new(revision));
    if seen_revision.get() != revision {
        seen_revision.set(revision);
        push_attempts.set(0);
        push_rules.clear();
        remember_with_key("devtools:push-rule-overrides", || {
            signal(std::collections::HashMap::<String, bool>::new())
        })
        .set(std::collections::HashMap::new());
    }
    let push_needs_fetch = match push_rules.value() {
        None => push_attempts.get() == 0,
        Some(Err(_)) => push_attempts.get() < 3,
        Some(Ok(_)) => false,
    };
    if push_needs_fetch && !push_rules.pending() {
        push_attempts.set(push_attempts.get() + 1);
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

    let developer_mode = settings.developer_mode;
    let preferences_rows = vec![
        ListItem(
            l10n::text("setting_developer_mode"),
            Some(l10n::text("setting_developer_mode_description")),
            None,
            Some(Icon(Symbols::admin_panel_settings).size(Sp(24.0))),
            Some(SwitchIndicator(developer_mode, Default::default())),
            Some({
                let store = store.clone();
                Rc::new(move || {
                    store.update_settings(|settings| {
                        settings.developer_mode = !settings.developer_mode
                    });
                })
            }),
            None,
            ListItemConfig {
                two_line_height: Dp(64.0),
                ..supporting_small()
            },
        ),
        {
            let log_menu = remember_with_key("devtools:log-level", MenuState::new);
            let mut level_rows = Vec::new();
            for label in LOG_LEVELS {
                let store = store.clone();
                level_rows.push(DropdownMenuEntry::Item(DropdownMenuItem::new(
                    label,
                    move || {
                        store.update_settings(|settings| {
                            settings.developer_log_level = label.to_owned();
                        });
                    },
                )));
            }
            DropdownMenu(
                log_menu.clone(),
                Modifier::new(),
                ListItem(
                    l10n::text("developer_tools_log_level"),
                    Some(settings.developer_log_level.clone()),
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
            )
        },
    ];

    let trace_packs = trace_pack_keys(&settings.developer_trace_log_packs);
    let trace_rows: Vec<View> = TRACE_PACKS
        .iter()
        .map(|&(key, title)| {
            let checked = trace_packs.iter().any(|pack| pack == key);
            let store = store.clone();
            ListItem(
                title.to_owned(),
                None,
                None,
                None,
                Some(Switch(
                    checked,
                    move |enabled| {
                        store.update_settings(|settings| {
                            let mut packs = trace_pack_keys(&settings.developer_trace_log_packs);
                            if enabled {
                                if !packs.iter().any(|pack| pack == key) {
                                    packs.push(key.to_owned());
                                }
                            } else {
                                packs.retain(|pack| pack != key);
                            }
                            packs.sort();
                            settings.developer_trace_log_packs = packs.join(",");
                        });
                    },
                    Default::default(),
                )),
                None,
                None,
                ListItemConfig::default(),
            )
        })
        .collect();

    let mut session_rows = Vec::new();
    let user = store.active_user_id().unwrap_or_default();
    if !user.is_empty() {
        session_rows.push(copy_row(l10n::text("user_id"), user));
    }
    if let Some(Ok(id)) = device.value().as_ref()
        && !id.is_empty()
    {
        session_rows.push(copy_row(
            l10n::text("developer_tools_device_id"),
            (**id).clone(),
        ));
    }
    let homeserver = store.homeserver.get();
    if !homeserver.trim().is_empty() {
        session_rows.push(copy_row(l10n::text("homeserver"), homeserver));
    }

    let build_rows = vec![
        ListItem(
            l10n::text_with("about_version", &[env!("CARGO_PKG_VERSION")]),
            Some(l10n::text_with(
                "developer_tools_platform",
                &[platform_name()],
            )),
            None,
            None,
            None,
            None,
            None,
            ListItemConfig::default(),
        ),
        copy_row(
            l10n::text("developer_tools_git_branch"),
            option_env!("GIT_BRANCH").unwrap_or("unknown").to_owned(),
        ),
        copy_row(
            l10n::text("developer_tools_git_sha"),
            option_env!("GIT_SHA").unwrap_or("unknown").to_owned(),
        ),
    ];

    let sizes_label = sizes
        .value()
        .and_then(Result::ok)
        .map(|sizes| store_sizes_label(&sizes))
        .unwrap_or_else(|| "—".to_owned());
    let cache_rows = vec![
        ListItem(
            l10n::text("developer_tools_store_sizes"),
            Some(sizes_label),
            None,
            None,
            None,
            None,
            None,
            ListItemConfig::default(),
        ),
        ListItem(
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
        ),
        ListItem(
            l10n::text("clear_search_index"),
            None,
            None,
            None,
            None,
            Some({
                let (store, clear_index) = (store.clone(), clear_index.clone());
                Rc::new(move || {
                    if !clear_index.pending() {
                        clear_index.start(&store, |core| async move {
                            core.rebuild_search_index().await
                        });
                    }
                })
            }),
            None,
            ListItemConfig::default(),
        ),
    ];

    let rules = push_rules.value().and_then(Result::ok).unwrap_or_default();
    let rule_overrides = remember_with_key("devtools:push-rule-overrides", || {
        signal(std::collections::HashMap::<String, bool>::new())
    });
    let push_rule_rows: Vec<View> = rules
        .iter()
        .map(|rule| {
            let (kind, rule_id, enabled) = (rule.kind.clone(), rule.rule_id.clone(), rule.enabled);
            let store = store.clone();
            let override_key = format!("{:?}:{}", kind, rule_id);
            let shown = rule_overrides
                .get()
                .get(&override_key)
                .copied()
                .unwrap_or(enabled);
            let overrides = rule_overrides.clone();
            ListItem(
                rule_id.clone(),
                Some(format!("{:?} · {}", kind, rule.actions.join(", "))),
                None,
                None,
                Some(Switch(
                    shown,
                    move |value| {
                        let mut map = overrides.get();
                        map.insert(override_key.clone(), value);
                        overrides.set(map);
                        let _ = store.commands.send(Command::SetPushRuleEnabled {
                            kind: kind.clone(),
                            rule_id: rule_id.clone(),
                            enabled: value,
                        });
                    },
                    Default::default(),
                )),
                None,
                None,
                ListItemConfig::default(),
            )
        })
        .collect();

    let push_history = store.push_history.get();
    let push_history_rows: Vec<View> = if push_history.is_empty() {
        vec![ListItem(
            l10n::text("developer_tools_no_push_history"),
            None,
            None,
            None,
            None,
            None,
            None,
            ListItemConfig::default(),
        )]
    } else {
        push_history
            .iter()
            .take(20)
            .map(|entry| {
                let raw = entry.raw.clone();
                ListItem(
                    format!("{} \u{b7} {}", entry.platform, entry.summary),
                    Some(entry.raw.chars().take(160).collect()),
                    None,
                    None,
                    None,
                    Some(Rc::new(move || {
                        let _ = crate::platform::clipboard_write(&raw);
                    })),
                    None,
                    supporting_small(),
                )
            })
            .collect()
    };

    let sections = vec![
        settings_section(l10n::text("developer_tools_preferences"), preferences_rows),
        settings_section(l10n::text("developer_tools_trace_logs"), trace_rows),
        settings_section(l10n::text("developer_tools_session"), session_rows),
        settings_section(l10n::text("developer_tools_build"), build_rows),
        settings_section(l10n::text("developer_tools_cache"), cache_rows),
        settings_section(l10n::text("developer_tools_push_rules"), push_rule_rows),
        settings_section(
            l10n::text("developer_tools_push_history"),
            push_history_rows,
        ),
        settings_section(
            l10n::text("developer_tools_crash"),
            vec![ListItem(
                l10n::text("developer_tools_crash"),
                None,
                None,
                None,
                None,
                Some(Rc::new(|| panic!("Developer tools crash requested"))),
                None,
                ListItemConfig::default(),
            )],
        ),
    ];
    let body =
        scrolling(
            "devtools:scroll",
            Column(Modifier::new().fill_max_width().padding_values(
                crate::components::core::pad_hv(Dp::ZERO, theme::spacing::SM),
            ))
            .with_children(sections),
        );
    page(bar, body, None)
}
