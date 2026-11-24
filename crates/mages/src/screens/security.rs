use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use mages_core::{DeviceSummary, OwnProfile, ProfileField, RecoveryState, VerifEvent};
use repose_core::prelude::*;
use repose_core::{FontWeight, PaddingValues, TextAlign};
use repose_material::Icon;
use repose_material::material3::*;
use repose_ui::*;

use super::layout::*;
use crate::{
    components::{avatar::avatar, core::icon_button},
    l10n,
    request::Request,
    store::{Command, Store},
    symbols::Symbols,
};

fn action_card(
    title: String,
    subtitle: String,
    icon: repose_material::Symbol,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().weight(1.0).on_click(move || click()),
            color: theme().surface_container,
            shape_radius: Dp(12.0),
            ..Default::default()
        },
        move || {
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::CENTER),
            )
            .child((
                Icon(icon).size(Sp(32.0)).color(if enabled {
                    theme().primary
                } else {
                    theme().on_surface_variant
                }),
                Text(title)
                    .size(theme().typography.title_small)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_align(TextAlign::Center),
                Text(subtitle)
                    .size(theme().typography.body_small)
                    .color(theme().on_surface_variant)
                    .text_align(TextAlign::Center),
            ))
        },
    )
}

fn device_card(s: &Rc<Store>, d: &DeviceSummary, verify: &Rc<dyn Fn(String)>) -> View {
    let detail = d.device_id.clone();
    let mut line = vec![
        Icon(if d.verified {
            Symbols::verified_user
        } else {
            Symbols::devices
        })
        .size(Sp(40.0))
        .color(if d.verified {
            crate::theme::VERIFIED
        } else {
            theme().on_surface_variant
        }),
        Column(Modifier::new().weight(1.0).gap(Dp(2.0))).child((
            Text(d.display_name.clone())
                .size(theme().typography.title_small)
                .font_weight(FontWeight::MEDIUM),
            Text(detail)
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant),
            if d.is_own {
                Box(Modifier::new()
                    .background(theme().secondary_container)
                    .clip_rounded(Dp(8.0))
                    .padding_values(PaddingValues {
                        left: Dp(6.0),
                        right: Dp(6.0),
                        top: Dp(2.0),
                        bottom: Dp(2.0),
                    }))
                .child(
                    Text(l10n::text("this_device"))
                        .size(theme().typography.label_small)
                        .color(theme().on_secondary_container),
                )
            } else {
                Box(Modifier::new())
            },
        )),
    ];
    if d.verified {
        line.push(
            Icon(Symbols::check_circle)
                .size(Sp(24.0))
                .color(crate::theme::VERIFIED),
        );
    } else if !d.is_own {
        let v = verify.clone();
        let id = d.device_id.clone();
        line.push(Button(
            Modifier::new(),
            move || v(id.clone()),
            ButtonConfig::default(),
            || Text(l10n::text("verify")),
        ));
    }
    let _ = s;
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            color: if d.verified {
                theme().secondary_container
            } else {
                theme().surface_container
            },
            shape_radius: Dp(16.0),
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding(Dp(14.0))
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER))
            .with_children(line)
        },
    )
}

fn load_once<T: Send + 'static, F, Fut>(
    loaded: &Rc<Cell<bool>>,
    failed: &Rc<Cell<bool>>,
    req: &Rc<Request<T>>,
    s: &Rc<Store>,
    task: F,
) where
    F: FnOnce(Arc<mages_core::CoreClient>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, mages_core::FfiError>> + Send + 'static,
{
    if !loaded.get() && !failed.get() && !req.pending() && req.value().is_none() {
        let (s, r) = (s.clone(), req.clone());
        r.start(&s, task);
    }
}

fn devices_tab(
    s: &Rc<Store>,
    on_verify_user: Rc<dyn Fn()>,
    grant: Rc<crate::components::qr_grant_dialog::GrantDialog>,
) -> View {
    let devices = remember_with_key("security:devices", || {
        RefCell::new(Vec::<DeviceSummary>::new())
    });
    let devices_loaded = remember_with_key("security:devices-loaded", || Cell::new(false));
    let devices_failed = remember_with_key("security:devices-failed", || Cell::new(false));
    let load = remember_with_key("security:load-devices", Request::<Vec<DeviceSummary>>::new);
    load_once(&devices_loaded, &devices_failed, &load, s, |c| async move {
        c.devices().await
    });
    if let Some(result) = load.take() {
        match result {
            Ok(list) => {
                *devices.borrow_mut() = (*list).clone();
                devices_loaded.set(true);
                devices_failed.set(false);
            }
            Err(e) => {
                devices_failed.set(true);
                crate::app::show_snackbar(e);
            }
        }
    }

    let recovery = remember_with_key("security:recovery-state", || {
        RefCell::new(None::<RecoveryState>)
    });
    let rec_loaded = remember_with_key("security:recovery-loaded", || Cell::new(false));
    let rec_req = remember_with_key("security:load-recovery", Request::<RecoveryState>::new);
    load_once(&rec_loaded, &devices_failed, &rec_req, s, |c| async move {
        Ok(c.recovery_state())
    });
    if let Some(Ok(state)) = rec_req.take() {
        *recovery.borrow_mut() = Some(*state);
        rec_loaded.set(true);
    }

    let recovery_key = remember_with_key("security:recovery-key", Request::<String>::new);
    let recovery_key_text =
        remember_with_key("security:recovery-key-text", || signal(String::new()));
    let recovery_copied = remember_with_key("security:recovery-copied", || signal(false));
    if let Some(result) = recovery_key.take() {
        match result {
            Ok(key) => recovery_key_text.set((*key).clone()),
            Err(e) => crate::app::show_snackbar(e),
        }
    }
    let enter_state = remember_with_key("security:enter-key-dialog", DialogState::new);
    let enter_key = remember_with_key("security:enter-key-field", || signal(String::new()));

    let mut items = vec![section("encryption")];
    let rec = recovery.borrow().clone().unwrap_or(RecoveryState::Unknown);
    let (title, subtitle, icon) = match rec {
        RecoveryState::Enabled => (
            l10n::text("change_recovery_key"),
            l10n::text("recovery_enabled_subtitle"),
            Symbols::key,
        ),
        RecoveryState::Incomplete => (
            l10n::text("enter_recovery_key"),
            l10n::text("recovery_incomplete_subtitle"),
            Symbols::key,
        ),
        _ => (
            l10n::text("set_up_recovery"),
            l10n::text("recovery_disabled_subtitle"),
            Symbols::key,
        ),
    };
    let key_store = s.clone();
    let reset = matches!(rec, RecoveryState::Enabled);
    let incomplete = matches!(rec, RecoveryState::Incomplete);
    let enter_show = enter_state.clone();
    items.push(
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp::ZERO,
                bottom: Dp(16.0),
            })
            .gap(Dp(12.0))
            .align_items(AlignItems::START))
        .child((
            action_card(title, subtitle, icon, true, move || {
                if incomplete {
                    enter_show.show();
                    return;
                }
                let st = key_store.clone();
                let req = recovery_key.clone();
                req.start(&st, move |c| async move { c.recovery_key(reset).await });
            }),
            action_card(
                l10n::text("verify_user"),
                l10n::text("verify_another_user"),
                Symbols::verified_user,
                true,
                { move || on_verify_user() },
            ),
        )),
    );
    items.push(crate::components::core::list_item_divider());

    let checked = matches!(rec, RecoveryState::Enabled | RecoveryState::Incomplete);
    let key_store = s.clone();
    items.push(ListItem(
        l10n::text("key_storage"),
        Some(l10n::text("key_storage_subtitle")),
        None,
        None,
        Some(Switch(
            checked,
            move |v| {
                let _ = key_store
                    .commands
                    .send(Command::SessionJob(Box::new(move |c| {
                        tokio::spawn(async move {
                            if let Some(c) = c {
                                let _ = c.set_key_backup_enabled(v).await;
                            }
                        });
                    })));
            },
            SwitchConfig::default(),
        )),
        None,
        None,
        Default::default(),
    ));
    if !checked {
        items.push(
            Text(l10n::text("key_storage_disabled_error"))
                .size(theme().typography.body_small)
                .color(theme().error)
                .modifier(Modifier::new().padding_values(PaddingValues {
                    left: Dp(16.0),
                    ..PaddingValues::default()
                })),
        );
    }
    let share_checked = s.share_history_on_invite();
    let share = s.clone();
    items.push(ListItem(
        l10n::text("share_history_on_invite"),
        Some(l10n::text(
            "share_encrypted_history_with_invited_users_requires_app_restart",
        )),
        None,
        Some(Icon(Symbols::history).size(Sp(24.0))),
        Some(Switch(
            share_checked,
            move |v| share.set_share_history_on_invite(v),
            SwitchConfig::default(),
        )),
        None,
        None,
        Default::default(),
    ));
    items.push(crate::components::core::list_item_divider());
    items.push(ListItem(
        l10n::text("qr_link_device"),
        Some(l10n::text("qr_link_device_subtitle")),
        None,
        Some(Icon(Symbols::qr_code_2).size(Sp(24.0))),
        None,
        Some(Rc::new(move || grant.open())),
        None,
        Default::default(),
    ));
    items.push(crate::components::core::list_item_divider());

    let refresh_loaded = devices_loaded.clone();
    let refresh_failed = devices_failed.clone();
    items.push(
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .child((
            section("your_devices"),
            icon_button(Symbols::refresh, {
                let r = load.clone();
                let st = s.clone();
                move || {
                    refresh_loaded.set(false);
                    refresh_failed.set(false);
                    let (st, r) = (st.clone(), r.clone());
                    r.start(&st, |c| async move { c.devices().await });
                }
            }),
        )),
    );

    let verify = remember_with_key("security:verify-device", Request::<bool>::new);
    if let Some(Err(e)) = verify.take() {
        crate::app::show_snackbar(e);
    }
    let on_verify: Rc<dyn Fn(String)> = Rc::new({
        let st = s.clone();
        move |id| {
            let user = st.active_user_id().unwrap_or_default();
            let _ = st.commands.send(Command::Verify {
                user,
                device: Some(id.clone()),
                incoming: None,
            });
        }
    });
    let devices_list = devices.borrow();
    if devices_list.is_empty() && !devices_failed.get() {
        items.push(
            Column(
                Modifier::new()
                    .fill_max_width()
                    .height(Dp(200.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER)
                    .gap(Dp(8.0)),
            )
            .child((
                Icon(Symbols::devices)
                    .size(Sp(64.0))
                    .color(theme().on_surface_variant.with_alpha_f32(0.6)),
                Text(l10n::text("no_devices_found"))
                    .size(theme().typography.title_medium)
                    .color(theme().on_surface_variant),
                Text(l10n::text("try_refreshing"))
                    .size(theme().typography.body_medium)
                    .color(theme().on_surface_variant),
            )),
        );
    }
    for d in devices_list.iter() {
        items.push(device_card(s, d, &on_verify));
    }
    drop(devices_list);
    if devices_failed.get() {
        let (f, l, r, st) = (
            devices_failed.clone(),
            devices_loaded.clone(),
            load.clone(),
            s.clone(),
        );
        items.push(button(l10n::text("retry"), true, move || {
            f.set(false);
            l.set(false);
            let (st, r) = (st.clone(), r.clone());
            r.start(&st, |c| async move { c.devices().await });
        }));
    }
    let key_state = remember_with_key("security:recovery-key-dialog", DialogState::new);
    let key_value = recovery_key_text.get();
    if !key_value.is_empty() {
        key_state.show();
    } else {
        key_state.dismiss();
    }
    let copy = key_value.clone();
    let key_dialog = Dialog(
        key_state.clone(),
        Modifier::new(),
        DialogProperties::default(),
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().padding(Dp(20.0)),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Text(l10n::text("recovery_key"))
                        .size(theme().typography.title_medium)
                        .font_weight(FontWeight::SEMI_BOLD),
                    Text(copy.clone())
                        .size(theme().typography.body_medium)
                        .selectable(|_| {}),
                    super::layout::button_with_icon(
                        if recovery_copied.get() {
                            l10n::text("copied")
                        } else {
                            l10n::text("copy")
                        },
                        if recovery_copied.get() {
                            Symbols::check
                        } else {
                            Symbols::content_copy
                        },
                        true,
                        {
                            let key = key_value.clone();
                            let state = key_state.clone();
                            let copied = recovery_copied.clone();
                            move || {
                                if let Ok(mut c) = arboard::Clipboard::new() {
                                    let _ = c.set_text(key.clone());
                                }
                                copied.set(true);
                                state.dismiss();
                            }
                        },
                    ),
                ))
            },
        ),
    );
    let enter_focus = remember_with_key(
        "security:enter-key-focus",
        repose_core::runtime::FocusRequester::new,
    );
    repose_core::timer::scoped_delay(std::time::Duration::from_millis(300), {
        let focus = enter_focus.clone();
        move || focus.request_focus()
    });
    let enter_value = enter_key.get();
    let enter_confirm = {
        let st = s.clone();
        let key = enter_value.clone();
        let state = enter_state.clone();
        button(l10n::text("verify"), !key.trim().is_empty(), move || {
            let st = st.clone();
            let key = key.clone();
            let state = state.clone();
            let _ = st.commands.send(Command::SessionJob(Box::new(move |c| {
                tokio::spawn(async move {
                    if let Some(c) = c {
                        let _ = c.recover_with_key(key).await;
                    }
                });
            })));
            state.dismiss();
        })
    };
    let enter_cancel = {
        let state = enter_state.clone();
        TextButton(
            Modifier::new(),
            move || state.dismiss(),
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )
    };
    let enter_dialog = Dialog(
        enter_state.clone(),
        Modifier::new(),
        DialogProperties::default(),
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().padding(Dp(20.0)),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Text(l10n::text("enter_recovery_key"))
                        .size(theme().typography.title_medium)
                        .font_weight(FontWeight::SEMI_BOLD),
                    OutlinedTextField(
                        Modifier::new()
                            .fill_max_width()
                            .focus_requester(enter_focus.as_ref().clone()),
                        enter_value.clone(),
                        {
                            let v = enter_key.clone();
                            move |x| v.set(x)
                        },
                        OutlinedTextFieldConfig {
                            label: Some(l10n::text("recovery_key_hint")),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    Row(Modifier::new()
                        .fill_max_width()
                        .gap(Dp(8.0))
                        .justify_content(JustifyContent::FLEX_END))
                    .child((enter_cancel, enter_confirm)),
                ))
            },
        ),
    );
    stacked(
        scrolling("security:devices-scroll", rows(items)),
        ZStack(Modifier::new().fill_max_size()).child((key_dialog, enter_dialog)),
    )
}

fn profile_tab(s: &Rc<Store>) -> View {
    let data = remember_with_key("security:profile-data", || RefCell::new(None::<OwnProfile>));
    let req = remember_with_key("security:profile", Request::<OwnProfile>::new);
    let loaded = remember_with_key("security:profile-loaded", || Cell::new(false));
    let failed = remember_with_key("security:profile-failed", || Cell::new(false));
    load_once(&loaded, &failed, &req, s, |c| async move {
        c.own_profile().await
    });
    if let Some(result) = req.take() {
        match result {
            Ok(p) => {
                *data.borrow_mut() = Some((*p).clone());
                loaded.set(true);
                failed.set(false);
            }
            Err(e) => {
                failed.set(true);
                crate::app::show_snackbar(e);
            }
        }
    }
    let profile = data.borrow().clone();
    let Some(profile) = profile else {
        if failed.get() {
            let (f, l, r, st) = (failed.clone(), loaded.clone(), req.clone(), s.clone());
            return error(l10n::text("failed_to_load"), move || {
                f.set(false);
                l.set(false);
                let (st, r) = (st.clone(), r.clone());
                r.start(&st, |c| async move { c.own_profile().await });
            });
        }
        return loading();
    };
    let user = profile.user_id.clone();
    let name = remember_with_key(format!("security:name:{user}"), || {
        signal(profile.display_name.clone().unwrap_or_default())
    });
    let name_text = name.get().clone();
    let status = remember_with_key(format!("security:status:{user}"), || {
        RefCell::new((
            profile.status_emoji.clone().unwrap_or_default(),
            profile.status_text.clone().unwrap_or_default(),
        ))
    });
    let fields = remember_with_key(
        format!("security:fields:{user}"),
        Request::<Vec<ProfileField>>::new,
    );
    let fields_loaded = remember_with_key(format!("security:fields-loaded:{user}"), || {
        Cell::new(false)
    });
    load_once(&fields_loaded, &failed, &fields, s, |c| async move {
        c.own_profile_fields().await
    });
    if let Some(Ok(list)) = fields.take() {
        fields_loaded.set(true);
    }
    let field_dialog = remember_with_key("security:profile-field-dialog", DialogState::new);
    let field_name = remember_with_key("security:profile-field-name", || signal(String::new()));
    let field_value = remember_with_key("security:profile-field-value", || signal(String::new()));

    let ignored = remember_with_key(
        format!("security:ignored:{user}"),
        Request::<Vec<String>>::new,
    );
    let ignored_loaded = remember_with_key(format!("security:ignored-loaded:{user}"), || {
        Cell::new(false)
    });
    load_once(&ignored_loaded, &failed, &ignored, s, |c| async move {
        c.ignored_users().await
    });
    if let Some(Ok(list)) = ignored.take() {
        ignored_loaded.set(true);
    }

    let mut items = vec![
        Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    left: Dp::ZERO,
                    right: Dp::ZERO,
                    top: Dp(16.0),
                    bottom: Dp::ZERO,
                })
                .align_items(AlignItems::CENTER)
                .gap(Dp(8.0)),
        )
        .child((
            avatar(
                s,
                &name_text,
                profile.avatar_url.as_deref(),
                Dp(128.0),
                theme().primary_container,
                theme().on_primary_container,
            ),
            Text(user.clone())
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant),
        )),
        Box(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp::ZERO,
                bottom: Dp::ZERO,
            }))
        .child(OutlinedTextField(
            Modifier::new().fill_max_width(),
            name_text.clone(),
            {
                let v = name.clone();
                move |x| v.set(x)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("profile_display_name")),
                enabled: profile.can_change_display_name,
                ..Default::default()
            },
        )),
    ];
    let save_enabled = name_text.trim() != profile.display_name.clone().unwrap_or_default().trim();
    items.push(
        Box(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp::ZERO,
                bottom: Dp::ZERO,
            }))
        .child(button(l10n::text("save"), save_enabled, {
            let st = s.clone();
            let (u, n) = (user.clone(), name.clone());
            move || {
                let value = if n.get().trim().is_empty() {
                    None
                } else {
                    Some(n.get())
                };
                let _ = st.commands.send(Command::SessionJob(Box::new(move |c| {
                    tokio::spawn(async move {
                        if let Some(c) = c {
                            let _ = c.set_display_name(value).await;
                        }
                    });
                })));
                let _ = u;
            }
        })),
    );
    let status_line = {
        let (e, t) = status.borrow().clone();
        if e.is_empty() && t.is_empty() {
            l10n::text("status_not_set")
        } else {
            format!("{e} {t}").trim().to_string()
        }
    };
    items.push(ListItem(
        status_line,
        Some(l10n::text("profile_status")),
        None,
        Some(Icon(Symbols::tag).size(Sp(24.0))),
        None,
        None,
        None,
        Default::default(),
    ));
    items.push(section("profile_fields"));
    items.push(super::layout::button_with_icon(
        l10n::text("add"),
        Symbols::add,
        true,
        {
            let state = field_dialog.clone();
            move || state.show()
        },
    ));
    if let Some(Ok(list)) = fields.value() {
        for f in list.iter() {
            items.push(ListItem(
                f.name.clone(),
                Some(f.value.clone()),
                None,
                None,
                None,
                None,
                None,
                Default::default(),
            ));
        }
    }
    items.push(section("ignored_users"));
    if let Some(Ok(list)) = ignored.value() {
        if list.is_empty() {
            items.push(
                Text(l10n::text("no_ignored_users"))
                    .size(theme().typography.body_medium)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp::ZERO,
                        bottom: Dp::ZERO,
                    })),
            );
        }
        for id in list.iter() {
            let st = s.clone();
            let mx = id.clone();
            items.push(ListItem(
                id.clone(),
                None,
                None,
                Some(Icon(Symbols::block).size(Sp(24.0))),
                Some(TextButton(
                    Modifier::new(),
                    move || {
                        let mx = mx.clone();
                        let _ = st.commands.send(Command::SessionJob(Box::new(move |c| {
                            tokio::spawn(async move {
                                if let Some(c) = c {
                                    let _ = c.unignore_user(mx).await;
                                }
                            });
                        })));
                    },
                    ButtonConfig::default(),
                    || Text(l10n::text("unignore")),
                )),
                None,
                None,
                Default::default(),
            ));
        }
    }
    let add_field = {
        let (st, state) = (s.clone(), field_dialog.clone());
        let (name, value) = (field_name.clone(), field_value.clone());
        let loaded = fields_loaded.clone();
        TextButton(
            Modifier::new(),
            move || {
                let n = name.get();
                let v = value.get();
                if n.trim().is_empty() || v.is_empty() {
                    return;
                }
                let _ = st.commands.send(Command::SessionJob(Box::new(move |c| {
                    tokio::spawn(async move {
                        if let Some(c) = c {
                            let _ = c.set_profile_field(n, v).await;
                        }
                    });
                })));
                loaded.set(false);
                name.set(String::new());
                value.set(String::new());
                state.dismiss();
            },
            ButtonConfig {
                enabled: !field_name.get().trim().is_empty() && !field_value.get().is_empty(),
                ..Default::default()
            },
            || Text(l10n::text("add")),
        )
    };
    let name_value = field_name.get();
    let value_value = field_value.get();
    let field_dialog_view = Dialog(
        field_dialog.clone(),
        Modifier::new(),
        DialogProperties::default(),
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().padding(Dp(20.0)),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Text(l10n::text("profile_fields"))
                        .size(theme().typography.title_medium)
                        .font_weight(FontWeight::SEMI_BOLD),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        name_value.clone(),
                        {
                            let v = field_name.clone();
                            move |x| v.set(x)
                        },
                        OutlinedTextFieldConfig {
                            label: Some(l10n::text("profile_field_name")),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        value_value.clone(),
                        {
                            let v = field_value.clone();
                            move |x| v.set(x)
                        },
                        OutlinedTextFieldConfig {
                            label: Some(l10n::text("profile_field_value")),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    Row(Modifier::new()
                        .fill_max_width()
                        .gap(Dp(8.0))
                        .justify_content(JustifyContent::FLEX_END))
                    .child((
                        TextButton(
                            Modifier::new(),
                            {
                                let state = field_dialog.clone();
                                move || state.dismiss()
                            },
                            ButtonConfig::default(),
                            || Text(l10n::text("cancel")),
                        ),
                        add_field,
                    )),
                ))
            },
        ),
    );
    stacked(
        scrolling(
            "security:profile-scroll",
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(12.0))
                    .gap(Dp(8.0)),
            )
            .with_children(items),
        ),
        ZStack(Modifier::new().fill_max_size()).child(field_dialog_view),
    )
}

pub fn security_screen(store: Rc<Store>) -> View {
    let grant = remember_with_key(
        "security:qr-grant",
        crate::components::qr_grant_dialog::GrantDialog::default,
    );
    let tab = remember_with_key("security:tab", || signal(0usize));
    let selected = tab.get();
    let search = remember_with_key("security:query", || signal(String::new()));
    let search_open = remember_with_key("security:search-open", || signal(false));
    let searching = search_open.get();
    let query = search.get();
    let verify_state = remember_with_key("security:verify-user-dialog", DialogState::new);
    let verify_id = remember_with_key("security:verify-user-id", || signal(String::new()));
    let open_verify: Rc<dyn Fn()> = Rc::new({
        let state = verify_state.clone();
        move || state.show()
    });
    let tabs = tabs(
        selected,
        vec![
            (l10n::text("devices"), Some(Symbols::devices)),
            (l10n::text("profile"), Some(Symbols::person)),
            (l10n::text("settings_tab"), Some(Symbols::settings)),
        ],
        {
            let t = tab.clone();
            move |i| t.set(i)
        },
    );
    let mut actions = Vec::new();
    if !searching && !store.settings.get().show_switch_account_button {
        let store = store.clone();
        actions.push(icon_button(Symbols::switch_account, move || {
            store.account_switcher_open.set(true)
        }));
    }
    if selected == 2 && !searching {
        let search_open = search_open.clone();
        actions.push(icon_button(Symbols::search, move || search_open.set(true)));
    }
    let title = if searching {
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            query.clone(),
            {
                let search = search.clone();
                move |value| search.set(value)
            },
            OutlinedTextFieldConfig {
                placeholder: Some(l10n::text("search_settings")),
                ..Default::default()
            },
        )
    } else {
        Text(l10n::text("security_settings"))
            .size(theme().typography.title_large)
            .font_weight(FontWeight::SEMI_BOLD)
            .max_lines(1)
            .overflow_ellipsize()
    };
    let back_store = store.clone();
    let bar = TopAppBar(
        title,
        None,
        Some(icon_button(Symbols::arrow_back, move || {
            if searching {
                search_open.set(false);
                search.set(String::new());
            } else {
                back_store.pop_route();
            }
        })),
        actions,
        TopAppBarConfig::default(),
    );
    let header = if searching {
        bar
    } else {
        Column(Modifier::new().fill_max_width()).child((bar, tabs))
    };
    let content = match selected {
        0 => devices_tab(&store, open_verify.clone(), grant.clone()),
        1 => profile_tab(&store),
        _ => super::settings::settings_content(store.clone(), query),
    };
    let id = verify_id.get();
    let valid = id.starts_with('@') && id.contains(':');
    let confirm = {
        let st = store.clone();
        let value = id.clone();
        let state = verify_state.clone();
        button(l10n::text("verify"), valid, move || {
            let _ = st.commands.send(Command::Verify {
                user: value.clone(),
                device: None,
                incoming: None,
            });
            state.dismiss();
        })
    };
    let body = OutlinedTextField(
        Modifier::new().fill_max_width(),
        id,
        {
            let v = verify_id.clone();
            move |x| v.set(x)
        },
        OutlinedTextFieldConfig {
            label: Some(l10n::text("user_id")),
            placeholder: Some(l10n::text("user_id_placeholder")),
            single_line: true,
            ..Default::default()
        },
    );
    let verify_dialog = form(
        verify_state.clone(),
        l10n::text("verify_user"),
        body,
        confirm,
    );
    let account_switcher =
        remember_with_key("security:account-switcher", || SheetState::new(Dp(250.0)));
    crate::components::sheets::sync_sheet_request(
        &account_switcher,
        store.account_switcher_open.get(),
        || {
            store.account_switcher_open.set(false);
        },
    );
    let mut overlays = vec![
        verify_dialog,
        crate::components::account_switcher::account_switcher_sheet(
            store.clone(),
            account_switcher,
        ),
    ];
    if let Some(v) = store.verification.get() {
        overlays.push(verification_sheet(&store, &v));
    }
    if let Some(grant) = grant.view(&store) {
        overlays.push(grant);
    }
    let frame = page(header, content, None);
    stacked(
        frame,
        ZStack(Modifier::new().fill_max_size()).with_children(overlays),
    )
}

fn verification_sheet(s: &Rc<Store>, v: &crate::store::Verification) -> View {
    let state = remember_with_key("security:verification-dialog", DialogState::new);
    state.show();
    let phase = match &v.phase {
        Some(VerifEvent::KeysExchanged { emojis, .. }) => emojis
            .iter()
            .map(|e| e.symbol.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        Some(
            VerifEvent::Requested { .. }
            | VerifEvent::Ready
            | VerifEvent::SasStarted
            | VerifEvent::Confirmed,
        ) => l10n::text("waiting_for_the_other_device"),
        Some(VerifEvent::Done) => l10n::text("verified"),
        Some(VerifEvent::Cancelled { reason } | VerifEvent::Error { message: reason }) => {
            reason.clone()
        }
        None => l10n::text("accept_to_continue_with_emoji_verification"),
    };
    let (store, user, flow) = (s.clone(), v.user.clone(), v.flow.clone());
    let dismiss = {
        let st = store.clone();
        let (u, f) = (user.clone(), flow.clone());
        Button(
            Modifier::new(),
            move || {
                let _ = st.commands.send(Command::RespondSas {
                    user: u.clone(),
                    flow: f.clone(),
                    matches: false,
                });
                st.verification.set(None);
            },
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )
    };
    let confirm = {
        let st = store.clone();
        let (u, f) = (user, flow);
        Button(
            Modifier::new(),
            move || {
                let _ = st.commands.send(Command::RespondSas {
                    user: u.clone(),
                    flow: f.clone(),
                    matches: true,
                });
                st.verification.set(None);
            },
            ButtonConfig::default(),
            || Text(l10n::text("they_match")),
        )
    };
    let body = Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(12.0))
            .gap(Dp(10.0)),
    )
    .child((
        Text(v.user.clone()).size(theme().typography.body_medium),
        Text(phase).size(theme().typography.title_large),
    ));
    Dialog(
        state.clone(),
        Modifier::new(),
        DialogProperties::default(),
        Box(Modifier::new()
            .background(theme().surface_container_high)
            .clip_rounded(Dp(24.0))
            .padding(Dp(20.0)))
        .child(Column(Modifier::new().gap(Dp(16.0))).child((
            body,
            Row(Modifier::new().gap(Dp(8.0))).child((dismiss, confirm)),
        ))),
    )
}
