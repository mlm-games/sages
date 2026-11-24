use super::{layout::*, preferences};
use crate::{
    l10n,
    settings::{CATEGORIES, ROWS, SettingControl, SettingRow, Settings},
    store::{Route, Store},
};
use repose_core::prelude::*;
use repose_material::material3::*;
use repose_ui::*;
use std::rc::Rc;

fn action(action: Option<&str>) -> Option<Route> {
    Some(match action? {
        "OpenWallpaperAction" => Route::Wallpaper,
        "OpenMessageMenuSettingsAction" => Route::MessageMenu,
        "OpenQuickReactionsAction" => Route::QuickReactions,
        "OpenNotificationRulesAction" => Route::NotificationRules,
        "OpenMediaCacheAction" => Route::MediaCache,
        _ => return None,
    })
}

fn labels(row: &SettingRow) -> Vec<String> {
    if let Some(values) = row.inline_options {
        values.iter().map(|v| v.to_string()).collect()
    } else if let Some(key) = row.options_key {
        (0..row.options_count)
            .map(|i| l10n::text(&format!("{key}.{i}")))
            .collect()
    } else {
        Vec::new()
    }
}

struct Editor {
    state: Rc<DialogState>,
    row: Signal<Option<&'static SettingRow>>,
    text: Rc<Signal<String>>,
}

const NETWORKS: [&str; 3] = ["Wi-Fi", "Mobile data", "Roaming"];

fn preference(
    s: &Rc<Store>,
    prefs: &mut Settings,
    row: &'static SettingRow,
    editor: &Rc<Editor>,
) -> View {
    let id = row.id;
    let title = l10n::text(row.title_key);
    let subtitle = row.description_key.map(l10n::text);
    let mut value = None;
    let mut trailing = None;
    let mut slider = None;
    let mut click: Option<Rc<dyn Fn()>> = None;
    match row.control {
        SettingControl::Toggle => {
            let checked = prefs.bool_field(id).unwrap_or(false);
            let link = s.clone();
            trailing = Some(Switch(
                checked,
                move |v| link.update_settings(|s| s.set_bool_field(id, v)),
                Default::default(),
            ));
            let link = s.clone();
            click = Some(Rc::new(move || {
                link.update_settings(|s| s.set_bool_field(id, !checked))
            }));
        }
        SettingControl::Button => {
            if let Some(route) = action(row.action) {
                let s = s.clone();
                click = Some(Rc::new(move || s.push_route(route.clone())));
            }
        }
        SettingControl::Slider => {
            let current = prefs.number_field(id).unwrap_or(row.min);
            value = Some(current.to_string());
            let link = s.clone();
            slider = Some(Slider(
                current as f32,
                (row.min as f32, row.max as f32),
                Some(row.step as f32),
                move |v| link.update_settings(|s| s.set_number_field(id, f64::from(v))),
                Default::default(),
            ));
        }
        control => {
            value = match control {
                SettingControl::Dropdown => labels(row).get(preferences::index(prefs, id)).cloned(),
                SettingControl::MultiDropdown => {
                    preferences::networks(prefs, id).map(|v| v.join(", "))
                }
                _ => Some(preferences::text_value(prefs, id)),
            };
            let edit = editor.clone();
            let text = value.clone().unwrap_or_default();
            click = Some(Rc::new(move || {
                edit.row.set(Some(row));
                edit.text.set(text.clone());
                edit.state.show();
            }));
        }
    }
    let mut lines = vec![Text(title).size(theme().typography.body_large)];
    for desc in [value, subtitle]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
    {
        lines.push(
            Text(desc)
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant),
        );
    }
    let mut line = vec![Column(Modifier::new().weight(1.0).gap(Dp(2.0))).with_children(lines)];
    line.extend(trailing);
    let mut outer = Modifier::new()
        .fill_max_width()
        .background(theme().surface_container_low)
        .clip_rounded(Dp(12.0))
        .padding(Dp(14.0));
    if let Some(cb) = click {
        outer = outer.on_click(move || cb());
    }
    let mut parts = vec![
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(Dp(12.0)))
        .with_children(line),
    ];
    parts.extend(slider);
    Column(outer).with_children(parts)
}

pub(super) fn settings_content(store: Rc<Store>, query: String) -> View {
    let mut prefs = store.settings.get();
    let state = remember_with_key("settings:editor:dialog", DialogState::new);
    let editor = remember_with_key("settings:editor", || Editor {
        state,
        row: signal(None),
        text: Rc::new(signal(String::new())),
    });
    let search = query.trim().to_lowercase();
    let mut groups = Vec::new();
    for &(id, _) in CATEGORIES {
        let mut group = Vec::new();
        for row in ROWS.iter().filter(|r| r.category == id) {
            if preferences::visible(&prefs, row)
                && (search.is_empty()
                    || [Some(row.title_key), row.description_key, Some(id)]
                        .into_iter()
                        .flatten()
                        .any(|key| l10n::text(key).to_lowercase().contains(&search)))
            {
                group.push(preference(&store, &mut prefs, row, &editor));
            }
        }
        if !group.is_empty() {
            groups.push(section(id).modifier(Modifier::new().fill_max_width().padding(Dp(12.0))));
            groups.push(
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .max_width(Dp(900.0))
                        .padding(Dp(12.0))
                        .gap(Dp(6.0)),
                )
                .with_children(group),
            );
        }
    }
    if groups.is_empty() {
        groups.push(Text(l10n::text("no_settings_found")));
    }
    let list = scrolling(
        "settings:scroll",
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(12.0))
                .align_items(AlignItems::CENTER),
        )
        .with_children(groups),
    );
    let Some(row) = editor.row.get() else {
        return list;
    };
    let id = row.id;
    let mut options = Vec::new();
    if matches!(
        row.control,
        SettingControl::Dropdown | SettingControl::MultiDropdown
    ) {
        let current = preferences::index(&mut prefs, id);
        let multi = row.control == SettingControl::MultiDropdown;
        for (i, label) in labels(row).into_iter().enumerate() {
            let checked = if multi {
                preferences::networks(&mut prefs, id)
                    .is_some_and(|v| v.iter().any(|x| x == NETWORKS[i]))
            } else {
                current == i
            };
            let link = store.clone();
            let dialog = editor.state.clone();
            options.push(action_row(
                label,
                None,
                if checked {
                    crate::symbols::Symbols::check_circle
                } else {
                    crate::symbols::Symbols::circle
                },
                move || {
                    link.update_settings(|s| {
                        if multi {
                            if let Some(items) = preferences::networks(s, id) {
                                let key = NETWORKS[i];
                                if checked {
                                    items.retain(|v| v != key)
                                } else {
                                    items.push(key.into())
                                }
                            }
                        } else {
                            preferences::select(s, id, i);
                        }
                    });
                    if !multi {
                        dialog.dismiss();
                    }
                },
            ));
        }
    } else {
        options.push(field(row.title_key, &editor.text));
    }
    let edit = editor.clone();
    let valid = row.control != SettingControl::Text
        || preferences::set_text(&mut prefs, id, editor.text.get());
    let ok = button(l10n::text("done"), valid, move || {
        if row.control == SettingControl::Text {
            store.update_settings(|s| {
                preferences::set_text(s, id, edit.text.get());
            });
        }
        edit.state.dismiss();
    });
    stacked(
        list,
        form(
            editor.state.clone(),
            l10n::text(row.title_key),
            rows(options),
            ok,
        ),
    )
}

pub fn settings_screen(store: Rc<Store>) -> View {
    page(
        toolbar(&store, l10n::text("settings"), vec![]),
        settings_content(store, String::new()),
        None,
    )
}
