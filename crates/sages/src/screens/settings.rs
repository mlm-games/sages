use super::{layout::*, preferences};
use crate::components::core::{empty_state, pad_hv};
use crate::symbols::Symbols;
use crate::{
    l10n,
    settings::{CATEGORIES, ROWS, SettingControl, SettingRow, Settings},
    store::{Route, Store},
};
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::*;
use repose_material::ripple::{RippleConfig, ripple};
use repose_ui::*;
use std::rc::Rc;

fn request_notification_permission(store: &Store) {
    let tx = store.commands.clone();
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(move || {
        let ok = crate::platform::request_notification_permission();
        let _ = tx.send(crate::store::Command::NotificationPermissionResult(ok));
    });
    #[cfg(target_family = "wasm")]
    {
        crate::platform::request_notification_permission_async(move |ok| {
            let _ = tx.send(crate::store::Command::NotificationPermissionResult(ok));
        });
    }
}

fn action(action: Option<&str>) -> Option<Route> {
    Some(match action? {
        "OpenWallpaperAction" => Route::Wallpaper,
        "OpenMessageMenuSettingsAction" => Route::MessageMenu,
        "OpenQuickReactionsAction" => Route::QuickReactions,
        "OpenNotificationRulesAction" => Route::NotificationRules,
        "OpenMediaCacheAction" => Route::MediaCache,
        "OpenAboutAction" => Route::About,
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
    number: Rc<Signal<f32>>,
    selection: Signal<Option<usize>>,
    networks: Signal<Vec<String>>,
    time: Signal<Option<Rc<TimePickerState>>>,
    distributor_state: Rc<DialogState>,
    distributors: Signal<Vec<(String, String)>>,
}

const NETWORKS: [&str; 3] = ["Wi-Fi", "Mobile data", "Roaming"];

fn preference(
    s: &Rc<Store>,
    prefs: &mut Settings,
    row: &'static SettingRow,
    editor: &Rc<Editor>,
) -> View {
    let id = row.id;
    let emoji_sheet = remember_with_key(format!("settings:dt-sheet:{id}"), SheetState::modal);
    let enabled = preferences::enabled(prefs, row);
    let title = l10n::text(row.title_key);
    let subtitle = row.description_key.map(l10n::text);
    let mut value = None;
    let mut trailing = None;
    let mut click: Option<Rc<dyn Fn()>> = None;
    match row.control {
        SettingControl::Time => {
            let minutes = prefs
                .number_field(id)
                .unwrap_or_default()
                .clamp(0.0, 1439.0) as u32;
            value = Some(format!("{:02}:{:02}", minutes / 60, minutes % 60));
            let edit = editor.clone();
            click = Some(Rc::new(move || {
                edit.time.set(Some(Rc::new(TimePickerState::new(
                    minutes / 60,
                    minutes % 60,
                ))));
                edit.row.set(Some(row));
                edit.state.show();
            }));
        }
        SettingControl::Toggle => {
            let checked = prefs.bool_field(id).unwrap_or(false);
            trailing = Some(SwitchIndicator(
                checked,
                SwitchConfig {
                    enabled,
                    ..Default::default()
                },
            ));
            let link = s.clone();
            click = Some(Rc::new(move || {
                if id == "block_invites" {
                    link.update_settings(|s| s.set_bool_field(id, !checked));
                    let _ = link
                        .commands
                        .send(crate::store::Command::SetInviteBlocking(!checked));
                } else if id == "app_lock_enabled"
                    && !checked
                    && !crate::platform::app_lock_available()
                {
                    crate::app::show_snackbar(crate::l10n::text("app_lock_requires_device_lock"));
                } else if id == "app_lock_enabled" && checked {
                    let _ = link
                        .commands
                        .send(crate::store::Command::RequestDisableAppLock);
                } else {
                    link.update_settings(|s| s.set_bool_field(id, !checked));
                }
            }));
        }
        SettingControl::Button => {
            if row.action == Some("OpenBubbleSettingsAction") {
                click = Some(Rc::new(move || crate::platform::open_bubble_settings()));
            } else if row.action == Some("TestNotificationAction") {
                let s = s.clone();
                click = Some(Rc::new(move || {
                    let settings = s.settings.get();
                    crate::platform::notify_room(
                        "Sages",
                        &crate::l10n::text("test_notification_body"),
                        "__test__",
                        None,
                        settings.notification_vibrate,
                        settings.notification_sound,
                        0,
                    );
                }));
            } else if row.action == Some("RequestNotificationPermissionAction") {
                let s = s.clone();
                click = Some(Rc::new(move || request_notification_permission(&s)));
            } else if row.action == Some("SelectUnifiedPushDistributorAction") {
                let edit = editor.clone();
                click = Some(Rc::new(move || {
                    edit.distributors
                        .set(crate::platform::unified_push_distributors());
                    edit.distributor_state.show();
                }));
            } else if row.action == Some("ReRegisterUnifiedPushAction") {
                click = Some(Rc::new(move || {
                    crate::platform::register_unified_push();
                    crate::app::show_snackbar(crate::l10n::text("unified_push_reregistering"));
                }));
            } else if row.action == Some("CopyUnifiedPushEndpointAction") {
                click = Some(Rc::new(
                    move || match crate::platform::unified_push_endpoint() {
                        Some(endpoint) => {
                            let _ = crate::platform::clipboard_write(&endpoint);
                            crate::app::show_snackbar(crate::l10n::text(
                                "unified_push_endpoint_copied",
                            ));
                        }
                        None => {
                            crate::app::show_snackbar(crate::l10n::text("unified_push_no_endpoint"))
                        }
                    },
                ));
            } else if let Some(route) = action(row.action) {
                let s = s.clone();
                click = Some(Rc::new(move || s.push_route(route.clone())));
            }
        }
        SettingControl::Slider => {
            let current = prefs.number_field(id).unwrap_or(row.min) as f32;
            value = Some(format_slider(current, row.step));
            let edit = editor.clone();
            click = Some(Rc::new(move || {
                edit.number.set(current);
                edit.row.set(Some(row));
                edit.state.show();
            }));
        }
        control => {
            let selected =
                (control == SettingControl::Dropdown).then(|| preferences::index(prefs, id));
            let networks = preferences::networks(prefs, id)
                .cloned()
                .unwrap_or_default();
            let text = preferences::text_value(prefs, id);
            value = match control {
                SettingControl::Dropdown => Some(
                    selected
                        .and_then(|index| labels(row).get(index).cloned())
                        .unwrap_or_else(|| "Unknown".to_string()),
                ),
                SettingControl::MultiDropdown => Some({
                    let ordered: Vec<&str> = NETWORKS
                        .iter()
                        .copied()
                        .filter(|network| networks.iter().any(|value| value == network))
                        .collect();
                    if ordered.is_empty() {
                        "(not set)".to_string()
                    } else {
                        ordered.join(", ")
                    }
                }),
                _ => Some(
                    if id == "message_double_tap_reaction" && text.starts_with("mxc://") {
                        l10n::text("quick_reactions_from_packs")
                    } else if text.trim().is_empty() {
                        "(empty)".to_string()
                    } else {
                        text.clone()
                    },
                ),
            };
            let edit = editor.clone();
            let emoji_sheet_click = emoji_sheet.clone();
            click = Some(Rc::new(move || {
                if id == "message_double_tap_reaction" {
                    emoji_sheet_click.show();
                    return;
                }
                edit.selection.set(selected);
                edit.networks.set(networks.clone());
                edit.text.set(text.clone());
                edit.row.set(Some(row));
                edit.state.show();
            }));
        }
    }
    let th = theme();
    let alpha = if enabled { 1.0 } else { 0.5 };
    let mut lines = vec![
        Text(title)
            .type_style(th.typography.body_large)
            .line_height(Sp(24.0))
            .color(th.on_surface.with_alpha_f32(alpha)),
    ];
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        lines.push(
            Text(value)
                .type_style(th.typography.body_medium)
                .line_height(Sp(20.0))
                .color(th.on_surface_variant.with_alpha_f32(alpha)),
        );
    }
    if let Some(description) = subtitle.filter(|value| !value.is_empty()) {
        lines.push(Box(Modifier::new().height(Dp(2.0))));
        lines.push(
            Text(description)
                .type_style(th.typography.body_small)
                .line_height(Sp(16.0))
                .color(th.on_surface_variant.with_alpha_f32(alpha)),
        );
    }
    let mut line = vec![Column(Modifier::new().weight(1.0)).with_children(lines)];
    line.extend(trailing);
    let mut outer = Modifier::new()
        .fill_max_width()
        .min_height(Dp(48.0))
        .clip_rounded(Dp(14.0))
        .background(th.surface_variant.with_alpha_f32(0.40))
        .border(Dp(1.0), th.outline.with_alpha_f32(0.15), Dp(14.0))
        .padding_values(pad_hv(Dp(16.0), Dp(12.0)))
        .justify_content(JustifyContent::CENTER);
    if enabled && let Some(cb) = click {
        outer = outer
            .indication(ripple(RippleConfig::default()))
            .clickable()
            .on_click(move || cb());
    }
    let row_view = Box(Modifier::new().fill_max_width()).child(
        Column(outer).child(
            Row(Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER)
                .gap(Dp(16.0)))
            .with_children(line),
        ),
    );
    if id == "message_double_tap_reaction" {
        let choose_store = s.clone();
        let dismiss = emoji_sheet.clone();
        ZStack(Modifier::new()).child((
            row_view,
            ModalBottomSheet(
                emoji_sheet.clone(),
                Modifier::new(),
                Column(Modifier::new().fill_max_width().padding(Dp(16.0))).child(
                    crate::components::emoji_picker::emoji_browser(
                        choose_store.clone(),
                        "settings:double-tap-reaction",
                        Rc::new(move |emoji| {
                            choose_store.update_settings(|settings| {
                                settings.message_double_tap_reaction = emoji;
                            });
                            dismiss.dismiss();
                        }),
                    ),
                ),
                Default::default(),
            ),
        ))
    } else {
        row_view
    }
}

pub(super) fn settings_content(store: Rc<Store>, query: String) -> View {
    let mut prefs = store.settings.get();
    let state = remember_with_key("settings:editor:dialog", DialogState::new);
    let distributor_state = remember_with_key("settings:distributor-dialog", DialogState::new);
    let editor = remember_with_key("settings:editor", || Editor {
        state,
        row: signal(None),
        text: Rc::new(signal(String::new())),
        number: Rc::new(signal(0.0)),
        selection: signal(None),
        networks: signal(Vec::new()),
        time: signal(None),
        distributor_state,
        distributors: signal(Vec::new()),
    });
    let search = query.trim().to_lowercase();
    let reindex = remember_with_key(
        "settings:rebuild-search",
        crate::request::Request::<()>::new,
    );
    if let Some(Err(error)) = reindex.take() {
        crate::app::show_snackbar(error);
    }
    let mut groups = Vec::new();
    for &(id, _) in CATEGORIES {
        let mut group = Vec::new();
        for row in ROWS
            .iter()
            .filter(|r| r.category == id && crate::settings::row_platform_visible(r.id))
        {
            if search.is_empty()
                || [Some(row.title_key), row.description_key, Some(id)]
                    .into_iter()
                    .flatten()
                    .any(|key| l10n::text(key).to_lowercase().contains(&search))
            {
                group.push(preference(&store, &mut prefs, row, &editor));
            }
        }
        if id == crate::settings::CATEGORY_ADVANCED && prefs.developer_mode {
            let label = l10n::text("clear_search_index");
            if search.is_empty() || label.to_lowercase().contains(&search) {
                let (store, reindex) = (store.clone(), reindex.clone());
                group.push(ListItem(
                    label,
                    None,
                    None,
                    None,
                    None,
                    Some(Rc::new(move || {
                        if !reindex.pending() {
                            reindex.start(&store, |client| async move {
                                client.rebuild_search_index().await
                            });
                        }
                    })),
                    None,
                    ListItemConfig::default(),
                ));
            }
        }
        if !group.is_empty() {
            groups.push(
                Text(l10n::text(id))
                    .type_style(theme().typography.title_small)
                    .color(theme().primary)
                    .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                        left: Dp(16.0),
                        top: Dp(8.0),
                        bottom: Dp(4.0),
                        ..repose_core::PaddingValues::default()
                    })),
            );
            groups.push(
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding_values(pad_hv(Dp(16.0), Dp(0.0)))
                        .gap(Dp(4.0)),
                )
                .with_children(group),
            );
        }
    }
    let scroll = repose_ui::scroll::remember_scroll_state(format!("settings:scroll:{search}"));
    scroll.set_show_scrollbar(false);
    let list = if groups.is_empty() {
        empty_state(
            Icon(Symbols::search_off)
                .size(Sp(64.0))
                .color(theme().on_surface_variant.with_alpha_f32(0.6)),
            l10n::text("no_settings_found"),
            Some(l10n::text("try_different_search")),
            None,
        )
    } else {
        repose_ui::scroll::ScrollArea(
            Modifier::new().fill_max_size(),
            scroll,
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(repose_core::PaddingValues {
                        top: Dp(16.0),
                        bottom: Dp(16.0),
                        ..repose_core::PaddingValues::default()
                    })
                    .gap(Dp(4.0)),
            )
            .with_children(groups),
        )
    };
    let base = if let Some(row) = editor.row.get() {
        stacked(
            list,
            settings_editor(store.clone(), &mut prefs, row, &editor),
        )
    } else {
        list
    };
    if editor.distributor_state.is_visible() {
        stacked(base, distributor_dialog(&editor))
    } else {
        base
    }
}

fn option_row(
    modifier: Modifier,
    label: String,
    control: View,
    click: impl Fn() + 'static,
) -> View {
    Row(modifier
        .fill_max_width()
        .align_items(AlignItems::CENTER)
        .gap(Dp(12.0))
        .padding_values(pad_hv(Dp(16.0), Dp(12.0)))
        .indication(ripple(RippleConfig::default()))
        .clickable()
        .on_click(click))
    .child((
        control,
        Text(label).type_style(theme().typography.body_large),
    ))
}

fn checkbox_row(label: String, checked: bool, click: impl Fn() + 'static) -> View {
    option_row(
        Modifier::new().semantics(Semantics {
            role: Role::Checkbox,
            label: Some(label.clone()),
            checked: Some(checked),
            enabled: true,
            ..Default::default()
        }),
        label,
        CheckboxIndicator(checked, Default::default()),
        click,
    )
}

fn format_slider(value: f32, step: f64) -> String {
    if step < 1.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    }
}

fn time_editor(store: Rc<Store>, row: &'static SettingRow, editor: &Editor) -> View {
    let Some(time) = editor.time.get() else {
        return Box(Modifier::new());
    };
    let state = editor.state.clone();
    let cancel = state.clone();
    let apply = state.clone();
    TimePicker24HourDialog(
        state,
        time.clone(),
        Text(l10n::text(row.title_key)).type_style(theme().typography.body_large),
        TextButton(
            Modifier::new(),
            move || cancel.dismiss(),
            Default::default(),
            || Text(l10n::text("cancel")),
        ),
        TextButton(
            Modifier::new(),
            move || {
                let (hour, minute) = time.selected_time();
                store.update_settings(|settings| {
                    settings.set_number_field(row.id, f64::from(hour * 60 + minute));
                });
                apply.dismiss();
            },
            Default::default(),
            || Text(l10n::text("apply")),
        ),
    )
}

fn distributor_dialog(editor: &Editor) -> View {
    let th = theme();
    let distributors = editor.distributors.get();
    let body: View = if distributors.is_empty() {
        Text(l10n::text("unified_push_no_distributor"))
            .type_style(th.typography.body_medium)
            .color(th.on_surface)
    } else {
        let mut rows: Vec<View> = Vec::new();
        for (package, name) in distributors {
            let state = editor.distributor_state.clone();
            let pkg = package.clone();
            let click_name = name.clone();
            rows.push(TextButton(
                Modifier::new().fill_max_width(),
                move || {
                    if crate::platform::select_unified_push_distributor(&pkg) {
                        crate::app::show_snackbar(click_name.clone());
                    }
                    state.dismiss();
                },
                Default::default(),
                move || Text(name.clone()),
            ));
        }
        Column(Modifier::new().fill_max_width().gap(Dp(4.0))).with_children(rows)
    };
    let cancel = editor.distributor_state.clone();
    AlertDialog(
        editor.distributor_state.clone(),
        Text(l10n::text("setting_select_unified_push_distributor"))
            .type_style(th.typography.headline_small),
        body,
        TextButton(
            Modifier::new(),
            move || cancel.dismiss(),
            Default::default(),
            || Text(l10n::text("cancel")),
        ),
        None,
        AlertDialogConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: th.surface,
            ..Default::default()
        },
    )
}

fn settings_editor(
    store: Rc<Store>,
    prefs: &mut Settings,
    row: &'static SettingRow,
    editor: &Rc<Editor>,
) -> View {
    let id = row.id;
    if row.control == SettingControl::Time {
        return time_editor(store, row, editor);
    }
    let mut options = Vec::new();
    let mut valid = true;
    let confirm_label = match row.control {
        SettingControl::Dropdown => {
            let selected = editor.selection.get();
            let labels = labels(row);
            valid = selected.is_some_and(|index| index < labels.len());
            for (index, label) in labels.into_iter().enumerate() {
                let selection = editor.selection.clone();
                let choose = move || selection.set(Some(index));
                options.push(option_row(
                    Modifier::new(),
                    label,
                    RadioButton(
                        selected == Some(index),
                        choose.clone(),
                        RadioButtonConfig {
                            modifier: Modifier::new().size(Dp(48.0), Dp(48.0)),
                            ..Default::default()
                        },
                    ),
                    choose,
                ));
            }
            "select"
        }
        SettingControl::MultiDropdown => {
            let selected = editor.networks.get();
            let all = NETWORKS
                .iter()
                .all(|key| selected.iter().any(|item| item == key));
            let networks = editor.networks.clone();
            let select_all = move || {
                networks.set(if all {
                    Vec::new()
                } else {
                    NETWORKS.iter().map(|key| (*key).to_owned()).collect()
                });
            };
            options.push(checkbox_row(l10n::text("select_all"), all, select_all));
            options.push(HorizontalDivider(Default::default()));
            for (key, label) in NETWORKS.into_iter().zip(labels(row)) {
                let checked = selected.iter().any(|item| item == key);
                let networks = editor.networks.clone();
                let toggle = move || {
                    networks.update(|draft| {
                        if checked {
                            draft.retain(|item| item != key);
                        } else if !draft.iter().any(|item| item == key) {
                            draft.push(key.to_owned());
                        }
                    });
                };
                options.push(checkbox_row(label, checked, toggle));
            }
            "ok"
        }
        SettingControl::Slider => {
            let draft = editor.number.clone();
            options.push(
                Column(Modifier::new().fill_max_width()).child((
                    Text(format_slider(draft.get(), row.step))
                        .type_style(theme().typography.headline_medium),
                    Box(Modifier::new().height(Dp(16.0))),
                    Slider(
                        draft.get(),
                        (row.min as f32, row.max as f32),
                        Some(row.step as f32),
                        move |value| draft.set(value),
                        Default::default(),
                    ),
                    Row(Modifier::new()
                        .fill_max_width()
                        .justify_content(JustifyContent::SPACE_BETWEEN))
                    .child((
                        Text(format!("{:.1}", row.min)).type_style(theme().typography.label_small),
                        Text(format!("{:.1}", row.max)).type_style(theme().typography.label_small),
                    )),
                )),
            );
            "apply"
        }
        _ => {
            options.push(field(row.title_key, &editor.text));
            valid = matches!(
                id,
                "message_double_tap_reaction" | "status_message" | "proxy_url" | "element_call_url"
            );
            "ok"
        }
    };
    let scroll = repose_ui::scroll::remember_scroll_state(format!("settings:dialog-scroll:{id}"));
    scroll.set_show_scrollbar(false);
    let body =
        repose_ui::scroll::ScrollArea(Modifier::new().fill_max_width(), scroll, rows(options));
    let edit = editor.clone();
    let ok = TextButton(
        Modifier::new(),
        move || {
            if id == "media_previews" {
                use sages_core::MediaPreviewMode::{Off, On, Private};
                if let Some(mode) = edit
                    .selection
                    .get()
                    .and_then(|index| [On, Private, Off].get(index).copied())
                {
                    store.update_settings(|s| {
                        s.media_previews = match mode {
                            On => crate::settings::MediaPreviewsMode::On,
                            Private => crate::settings::MediaPreviewsMode::Private,
                            Off => crate::settings::MediaPreviewsMode::Off,
                        };
                    });
                    let _ = store
                        .commands
                        .send(crate::store::Command::SetMediaPreviews(mode));
                }
                edit.state.dismiss();
                edit.row.set(None);
                return;
            }
            store.update_settings(|settings| match row.control {
                SettingControl::Dropdown => {
                    if let Some(index) = edit.selection.get() {
                        preferences::select(settings, id, index);
                    }
                }
                SettingControl::MultiDropdown => {
                    if let Some(networks) = preferences::networks(settings, id) {
                        *networks = edit.networks.get();
                    }
                }
                SettingControl::Slider => {
                    settings.set_number_field(id, f64::from(edit.number.get()));
                }
                _ => {
                    preferences::set_text(settings, id, edit.text.get());
                }
            });
            edit.row.set(None);
            edit.state.dismiss();
        },
        ButtonConfig {
            enabled: valid,
            ..Default::default()
        },
        move || Text(l10n::text(confirm_label)),
    );
    let cancel = editor.state.clone();
    let cancel_row = editor.row.clone();
    AlertDialog(
        editor.state.clone(),
        Text(l10n::text(row.title_key)).type_style(theme().typography.headline_small),
        body,
        ok,
        Some(TextButton(
            Modifier::new(),
            move || {
                cancel_row.set(None);
                cancel.dismiss();
            },
            Default::default(),
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: theme().surface,
            properties: DialogProperties {
                on_dismiss_request: Some(Rc::new({
                    let row = editor.row.clone();
                    let state = editor.state.clone();
                    move || {
                        row.set(None);
                        state.dismiss();
                    }
                })),
                ..Default::default()
            },
            ..Default::default()
        },
    )
}

pub fn settings_screen(store: Rc<Store>) -> View {
    page(
        toolbar(&store, l10n::text("settings"), vec![]),
        settings_content(store, String::new()),
        None,
    )
}
