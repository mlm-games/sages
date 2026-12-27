use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use repose_core::Alignment;
use repose_core::prelude::*;
use repose_core::{FontWeight, PaddingValues, TextAlign};
use repose_material::Icon;
use repose_material::material3::*;
use repose_material::ripple::{RippleConfig, ripple};
use repose_ui::anim_ext::{
    AnimatedContent, AnimatedContentConfig, AnimatedVisibility, AnimatedVisibilityConfig,
    EnterTransition, ExitTransition,
};
use repose_ui::*;
use sages_core::{
    BackupState, DeviceSummary, DirectoryUser, OwnProfile, ProfileField, RecoveryState, VerifEvent,
};

use super::layout::*;
use crate::{
    components::{
        avatar::{avatar, editable_avatar},
        core::{empty_state, icon_button},
    },
    l10n,
    request::Request,
    store::{Command, Store},
    symbols::Symbols,
};

fn action_card(
    title: String,
    subtitle: String,
    icon: repose_material::Symbol,
    badge: Option<String>,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().weight(1.0).clickable().on_click(click),
            color: theme().surface_container,
            shape_radius: Dp(12.0),
            ..Default::default()
        },
        move || {
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .align_items(AlignItems::CENTER),
            )
            .with_children({
                let mut children = vec![
                    Icon(icon).size(Sp(32.0)).color(if enabled {
                        theme().primary
                    } else {
                        theme().on_surface_variant
                    }),
                    Box(Modifier::new().height(Dp(8.0))),
                    Text(title)
                        .size(theme().typography.title_small)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .text_align(TextAlign::Center)
                        .modifier(Modifier::new().fill_max_width()),
                    Text(subtitle)
                        .size(theme().typography.body_small)
                        .color(theme().on_surface_variant)
                        .text_align(TextAlign::Center)
                        .max_lines(2),
                ];
                if let Some(badge) = badge {
                    children.push(Box(Modifier::new().height(Dp(4.0))));
                    children.push(
                        Box(Modifier::new()
                            .background(theme().error_container)
                            .clip_rounded(Dp(8.0))
                            .padding_values(PaddingValues {
                                left: Dp(8.0),
                                right: Dp(8.0),
                                top: Dp(2.0),
                                bottom: Dp(2.0),
                            }))
                        .child(
                            Text(badge)
                                .size(theme().typography.label_small)
                                .color(theme().on_error_container),
                        ),
                    );
                }
                children
            })
        },
    )
}

#[derive(Clone, Copy, PartialEq)]
enum SecuritySheet {
    Setup { change: bool },
    EnterKey,
}

fn key_storage_enabled(state: BackupState, exists_on_server: bool) -> bool {
    match state {
        BackupState::Unknown => exists_on_server,
        BackupState::Disabling => false,
        _ => true,
    }
}

fn device_card(
    s: &Rc<Store>,
    d: &DeviceSummary,
    verify: &Rc<dyn Fn(String)>,
    on_rename: Option<Rc<dyn Fn()>>,
) -> View {
    let detail = d.device_id.clone();
    let mut line = vec![
        Icon(if d.verified {
            Symbols::verified_user_filled
        } else {
            Symbols::mobile
        })
        .size(Sp(40.0))
        .color(if d.verified {
            crate::theme::VERIFIED
        } else {
            theme().on_surface_variant
        }),
        Column(Modifier::new().weight(1.0)).child((
            Text(if d.display_name.trim().is_empty() {
                d.device_id.clone()
            } else {
                d.display_name.clone()
            })
            .size(theme().typography.title_small)
            .font_weight(FontWeight::MEDIUM),
            Text(detail)
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant),
            if d.signing_key_changed {
                Text(l10n::text("device_key_changed_warning"))
                    .size(theme().typography.body_small)
                    .color(theme().error)
            } else {
                Box(Modifier::new())
            },
            if d.is_own {
                Box(Modifier::new()
                    .background(theme().primary_container)
                    .clip_rounded(Dp(8.0))
                    .padding_values(PaddingValues {
                        left: Dp(4.0),
                        right: Dp(4.0),
                        top: Dp(2.0),
                        bottom: Dp(2.0),
                    }))
                .child(
                    Text(l10n::text("this_device"))
                        .size(theme().typography.label_small)
                        .color(theme().on_primary_container),
                )
            } else {
                Box(Modifier::new())
            },
        )),
    ];
    if let Some(rename) = on_rename {
        line.push(crate::components::core::icon_button(
            Symbols::edit,
            move || {
                rename();
            },
        ));
    }
    if d.verified {
        line.push(
            Icon(Symbols::check_circle)
                .size(Sp(24.0))
                .color(crate::theme::VERIFIED),
        );
    } else {
        let v = verify.clone();
        let id = d.device_id.clone();
        line.push(FilledTonalButton(
            Modifier::new(),
            move || v(id.clone()),
            ButtonConfig::default(),
            || Text(l10n::text("verify")),
        ));
    }
    let _ = s;
    Box(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            left: Dp(16.0),
            right: Dp(16.0),
            top: Dp(4.0),
            bottom: Dp(4.0),
        }))
    .child(Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            color: if d.verified {
                theme().secondary_container
            } else {
                theme().surface_container
            },
            shape_radius: Dp(12.0),
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER))
            .with_children(line)
        },
    ))
}

#[cfg(not(target_family = "wasm"))]
fn load_once<T: Send + 'static, F, Fut>(
    loaded: &Rc<Cell<bool>>,
    failed: &Rc<Cell<bool>>,
    req: &Rc<Request<T>>,
    s: &Rc<Store>,
    task: F,
) where
    F: FnOnce(Arc<sages_core::CoreClient>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, sages_core::FfiError>> + Send + 'static,
{
    if !loaded.get() && !failed.get() && !req.pending() && req.value().is_none() {
        let (s, r) = (s.clone(), req.clone());
        r.start(&s, task);
    }
}

const BIOGRAPHY_FIELD: &str = "gay.fomx.biography";
const BANNER_FIELD: &str = "chat.commet.profile_banner";

fn avatar_mime(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    }
}

fn stage_avatar(
    replace: &Signal<Option<Rc<(Vec<u8>, String, String)>>>,
    remove: &Signal<bool>,
    path: crate::platform::PickedFile,
) {
    let mime = avatar_mime(&path);
    match crate::platform::read_picked(&path) {
        Ok(bytes) => {
            replace.set(Some(Rc::new((
                bytes,
                mime.to_owned(),
                path.to_string_lossy().into_owned(),
            ))));
            remove.set(false);
        }
        Err(error) => crate::app::show_snackbar(error.to_string()),
    }
}

fn biography_body(value: Option<&str>) -> String {
    let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
        return String::new();
    };
    let Ok(element) = serde_json::from_str::<serde_json::Value>(value) else {
        return value.to_owned();
    };
    if let Some(text) = element.as_str() {
        return text.to_owned();
    }
    let texts = element.get("m.text").and_then(|text| text.as_array());
    let Some(texts) = texts else {
        return String::new();
    };
    let plain = |item: &&serde_json::Value| {
        item.get("mimetype")
            .and_then(|mime| mime.as_str())
            .is_none_or(|mime| mime == "text/plain")
    };
    texts
        .iter()
        .find(plain)
        .or_else(|| texts.first())
        .and_then(|item| item.get("body"))
        .and_then(|body| body.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn biography_json(text: &str) -> String {
    let rich = crate::components::markdown::rich_text_from_markdown(text);
    let mut texts = Vec::new();
    if let Some(html) = rich.html {
        texts.push(serde_json::json!({ "body": html, "mimetype": "text/html" }));
    }
    texts.push(serde_json::json!({ "body": rich.plain }));
    serde_json::json!({ "m.text": texts }).to_string()
}

#[cfg(target_family = "wasm")]
fn load_once<T: Send + 'static, F, Fut>(
    loaded: &Rc<Cell<bool>>,
    failed: &Rc<Cell<bool>>,
    req: &Rc<Request<T>>,
    s: &Rc<Store>,
    task: F,
) where
    F: FnOnce(Arc<sages_core::CoreClient>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, sages_core::FfiError>> + 'static,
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

    let backup = remember_with_key("security:backup-state-value", || {
        RefCell::new(None::<(BackupState, bool)>)
    });
    let backup_loaded = remember_with_key("security:backup-loaded", || Cell::new(false));
    let backup_failed = remember_with_key("security:backup-failed", || Cell::new(false));
    let backup_req = remember_with_key("security:load-backup", Request::<(BackupState, bool)>::new);
    load_once(
        &backup_loaded,
        &backup_failed,
        &backup_req,
        s,
        |c| async move {
            let state = c.backup_state();
            let exists = c.backup_exists_on_server(true).await;
            Ok((state, exists))
        },
    );
    if let Some(Ok(value)) = backup_req.take() {
        *backup.borrow_mut() = Some((*value).clone());
        backup_loaded.set(true);
    }

    let recovery = remember_with_key("security:recovery-state", || {
        RefCell::new(None::<RecoveryState>)
    });
    let rec_loaded = remember_with_key("security:recovery-loaded", || Cell::new(false));
    let rec_failed = remember_with_key("security:recovery-failed", || Cell::new(false));
    let rec_req = remember_with_key("security:load-recovery", Request::<RecoveryState>::new);
    load_once(&rec_loaded, &rec_failed, &rec_req, s, |c| async move {
        Ok(c.recovery_state())
    });
    if let Some(Ok(state)) = rec_req.take() {
        *recovery.borrow_mut() = Some(*state);
        rec_loaded.set(true);
    }

    let recovery_key = remember_with_key("security:recovery-key", Request::<String>::new);
    let recovery_changing = remember_with_key("security:recovery-changing", || signal(false));
    let encrypted_rooms = remember_with_key("security:encrypted-rooms", Request::<bool>::new);
    let recovery_warning = remember_with_key("security:recovery-warning", DialogState::new);
    if let Some(result) = encrypted_rooms.take() {
        match result {
            Ok(has_encrypted) if !*has_encrypted => {
                recovery_changing.set(true);
                recovery_key.start(s, |core| async move { core.recovery_key(true).await });
            }
            _ => recovery_warning.show(),
        }
    }
    let recovery_key_text =
        remember_with_key("security:recovery-key-text", || signal(String::new()));
    let recovery_copied = remember_with_key("security:recovery-copied", || signal(false));
    if let Some(result) = recovery_key.take() {
        match result {
            Ok(key) => {
                if key.trim().is_empty() {
                    crate::app::show_snackbar(l10n::text("recovery_returned_an_empty_key"));
                } else {
                    recovery_key_text.set((*key).clone());
                }
            }
            Err(e) => {
                let arg = if e.trim().is_empty() {
                    l10n::text("unknown_error")
                } else {
                    e.clone()
                };
                if recovery_changing.get() {
                    crate::app::show_snackbar(l10n::text_with(
                        "could_not_reset_recovery_key",
                        &[&arg],
                    ));
                } else {
                    crate::app::show_snackbar(l10n::text_with("recovery_error", &[&arg]));
                }
            }
        }
        recovery_changing.set(false);
    }
    let enter_key = remember_with_key("security:enter-key-field", || signal(String::new()));
    let security_sheet = remember_with_key("security:recovery-sheet-state", || {
        SheetState::new(Dp(480.0))
    });
    let active_sheet = remember_with_key("security:active-sheet", || signal(None::<SecuritySheet>));
    let enter_error = remember_with_key("security:enter-key-error", || signal(None::<String>));
    let enter_req = remember_with_key("security:enter-key-request", Request::<bool>::new);
    crate::components::sheets::sync_sheet_request(&security_sheet, active_sheet.get().is_some(), {
        let active_sheet = active_sheet.clone();
        let key_text = recovery_key_text.clone();
        move || {
            active_sheet.set(None);
            key_text.set(String::new());
        }
    });
    if let Some(result) = enter_req.take() {
        match result {
            Ok(ok) if *ok => {
                enter_error.set(None);
                active_sheet.set(None);
                crate::app::show_snackbar(l10n::text("recovery_successful"));
                rec_loaded.set(false);
                backup_loaded.set(false);
                rec_req.start(s, |c| async move { Ok(c.recovery_state()) });
                backup_req.start(s, |c| async move {
                    let state = c.backup_state();
                    let exists = c.backup_exists_on_server(true).await;
                    Ok((state, exists))
                });
            }
            _ => enter_error.set(Some(l10n::text("recovery_failed"))),
        }
    }

    let mut items = vec![
        Text(l10n::text("encryption"))
            .size(theme().typography.title_small)
            .font_weight(FontWeight::SEMI_BOLD)
            .color(theme().primary)
            .modifier(Modifier::new().padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp(16.0),
                bottom: Dp(8.0),
            })),
    ];
    let rec = recovery.borrow().clone().unwrap_or(RecoveryState::Unknown);
    let (backup_state, backup_exists) = backup
        .borrow()
        .clone()
        .unwrap_or((BackupState::Unknown, false));
    let key_storage: Option<bool> = backup
        .borrow()
        .as_ref()
        .map(|_| key_storage_enabled(backup_state, backup_exists));
    let current_device_verified = devices
        .borrow()
        .iter()
        .find(|device| device.is_own)
        .is_some_and(|device| device.verified);
    let badge = if matches!(rec, RecoveryState::Incomplete) && !current_device_verified {
        Some(l10n::text("incomplete_badge"))
    } else {
        None
    };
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
    let reset = matches!(rec, RecoveryState::Enabled);
    let incomplete = matches!(rec, RecoveryState::Incomplete);
    let open_sheet = active_sheet.clone();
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
            action_card(
                title,
                subtitle,
                icon,
                badge,
                key_storage == Some(true),
                move || {
                    if incomplete {
                        open_sheet.set(Some(SecuritySheet::EnterKey));
                    } else {
                        open_sheet.set(Some(SecuritySheet::Setup { change: reset }));
                    }
                },
            ),
            action_card(
                l10n::text("verify_user"),
                l10n::text("verify_another_user"),
                Symbols::verified_user_filled,
                None,
                true,
                { move || on_verify_user() },
            ),
        )),
    );
    items.push(HorizontalDivider(Default::default()));

    let key_toggle = remember_with_key("security:toggle-key-storage", Request::<bool>::new);
    if let Some(result) = key_toggle.take() {
        match result {
            Ok(ok) if *ok => {
                backup_loaded.set(false);
                backup_req.start(s, |c| async move {
                    let state = c.backup_state();
                    let exists = c.backup_exists_on_server(true).await;
                    Ok((state, exists))
                });
            }
            Ok(_) => crate::app::show_snackbar(l10n::text("failed_to_update_key_storage")),
            Err(e) => crate::app::show_snackbar(e),
        }
    }
    let key_busy = key_toggle.pending() || backup_state == BackupState::Disabling;
    let key_enabled = !key_busy && key_storage.is_some();
    let checked = key_storage.unwrap_or(false);
    let toggle_key_storage: Rc<dyn Fn()> = {
        let key_toggle = key_toggle.clone();
        let key_store = s.clone();
        let target = !checked;
        Rc::new(move || {
            key_toggle.start(&key_store, move |core| async move {
                Ok(core.set_key_backup_enabled(target).await)
            });
        })
    };
    items.push(ListItem(
        l10n::text("key_storage"),
        Some(l10n::text("key_storage_subtitle")),
        None,
        None,
        Some(if key_busy || key_storage.is_none() {
            CircularWavyProgressIndicator(
                None,
                CircularWavyProgressIndicatorConfig {
                    size: Dp(20.0),
                    ..Default::default()
                },
            )
        } else {
            SwitchIndicator(
                checked,
                SwitchConfig {
                    enabled: key_enabled,
                    ..Default::default()
                },
            )
        }),
        if key_enabled {
            Some(toggle_key_storage)
        } else {
            None
        },
        None,
        ListItemConfig {
            supporting_font_size: Some(theme().typography.body_small.font_size),
            supporting_line_height: Some(theme().typography.body_small.line_height),
            ..Default::default()
        },
    ));
    if key_storage == Some(false) {
        items.push(
            Text(l10n::text("key_storage_disabled_error"))
                .size(theme().typography.body_small)
                .color(theme().error)
                .modifier(Modifier::new().padding_values(PaddingValues {
                    left: Dp(16.0),
                    right: Dp(16.0),
                    top: Dp(4.0),
                    bottom: Dp(4.0),
                })),
        );
    }
    let share_checked = s.share_history_on_invite();
    let share = s.clone();
    items.push(HorizontalDivider(Default::default()));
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
        ListItemConfig {
            supporting_font_size: Some(theme().typography.body_small.font_size),
            supporting_line_height: Some(theme().typography.body_small.line_height),
            ..Default::default()
        },
    ));
    if !cfg!(target_family = "wasm") {
        items.push(HorizontalDivider(Default::default()));
        items.push(ListItem(
            l10n::text("qr_link_device"),
            Some(l10n::text("qr_link_device_subtitle")),
            None,
            Some(Icon(Symbols::qr_code_2).size(Sp(24.0))),
            None,
            Some(Rc::new(move || grant.open())),
            None,
            ListItemConfig {
                supporting_font_size: Some(theme().typography.body_small.font_size),
                supporting_line_height: Some(theme().typography.body_small.line_height),
                ..Default::default()
            },
        ));
    }
    items.push(HorizontalDivider(Default::default()));

    let refresh_loaded = devices_loaded.clone();
    let refresh_failed = devices_failed.clone();
    items.push(
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp(8.0),
                bottom: Dp(8.0),
            })
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .child((
            Text(l10n::text("your_devices"))
                .size(theme().typography.title_small)
                .font_weight(FontWeight::SEMI_BOLD)
                .color(theme().primary),
            if load.pending() {
                Box(Modifier::new()
                    .size(Dp(48.0), Dp(48.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(CircularWavyProgressIndicator(
                    None,
                    CircularWavyProgressIndicatorConfig {
                        size: Dp(20.0),
                        ..Default::default()
                    },
                ))
            } else {
                icon_button(Symbols::refresh, {
                    let r = load.clone();
                    let st = s.clone();
                    move || {
                        refresh_loaded.set(false);
                        refresh_failed.set(false);
                        let (st, r) = (st.clone(), r.clone());
                        r.start(&st, |c| async move { c.devices().await });
                    }
                })
            },
        )),
    );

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
    let renaming = remember_with_key("security:renaming-device", || signal(None::<DeviceSummary>));
    let rename_name = remember_with_key("security:rename-name", || signal(String::new()));
    let rename_state = remember_with_key("security:rename-device-dialog", DialogState::new);
    let on_rename: Rc<dyn Fn(DeviceSummary)> = Rc::new({
        let renaming = renaming.clone();
        let rename_name = rename_name.clone();
        let rename_state = rename_state.clone();
        move |d| {
            rename_name.set(
                if d.display_name.trim().is_empty() || d.display_name == d.device_id {
                    String::new()
                } else {
                    d.display_name.clone()
                },
            );
            renaming.set(Some(d));
            rename_state.show();
        }
    });
    let rename_req = remember_with_key("security:rename-device-request", Request::<()>::new);
    if let Some(result) = rename_req.take() {
        match result {
            Ok(_) => {
                renaming.set(None);
                rename_state.dismiss();
                devices_loaded.set(false);
                devices_failed.set(false);
                load.start(s, |c| async move { c.devices().await });
            }
            Err(e) => crate::app::show_snackbar(if e.trim().is_empty() {
                l10n::text("device_rename_failed")
            } else {
                l10n::text_with("failed_to_rename_device", &[&e])
            }),
        }
    }

    let devices_list = devices.borrow();
    if devices_list.is_empty() && !devices_failed.get() && !load.pending() {
        items.push(
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .align_items(AlignItems::CENTER),
            )
            .child((
                Icon(Symbols::devices_other)
                    .size(Sp(64.0))
                    .color(theme().on_surface_variant.with_alpha_f32(0.6)),
                Box(Modifier::new().height(Dp(16.0))),
                Text(l10n::text("no_devices_found"))
                    .size(theme().typography.title_medium)
                    .text_align(TextAlign::Center),
                Box(Modifier::new().height(Dp(8.0))),
                Text(l10n::text("try_refreshing"))
                    .size(theme().typography.body_medium)
                    .color(theme().on_surface_variant)
                    .text_align(TextAlign::Center),
            )),
        );
    }
    for d in devices_list.iter() {
        let on_rename = d.is_own.then(|| {
            let on_rename = on_rename.clone();
            let device = d.clone();
            Rc::new(move || on_rename(device.clone())) as Rc<dyn Fn()>
        });
        items.push(device_card(s, d, &on_verify, on_rename));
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
    let enter_focus = remember_with_key(
        "security:enter-key-focus",
        repose_core::runtime::FocusRequester::new,
    );
    repose_core::timer::scoped_delay(web_time::Duration::from_millis(300), {
        let focus = enter_focus.clone();
        let active = active_sheet.clone();
        move || {
            if matches!(active.get(), Some(SecuritySheet::EnterKey)) {
                focus.request_focus()
            }
        }
    });
    let generated_key = recovery_key_text.get();
    let key_working = recovery_key.pending();
    let sheet_th = theme();
    let mut sheet_children: Vec<View> =
        vec![Icon(Symbols::key).size(Sp(48.0)).color(sheet_th.primary)];
    match active_sheet.get() {
        Some(SecuritySheet::EnterKey) => {
            sheet_children.push(
                Text(l10n::text("recovery_key_prompt_title"))
                    .type_style(sheet_th.typography.title_large)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_align(TextAlign::Center),
            );
            sheet_children.push(
                Text(l10n::text("recovery_key_prompt_body"))
                    .type_style(sheet_th.typography.body_medium)
                    .color(sheet_th.on_surface_variant)
                    .text_align(TextAlign::Center),
            );
            let enter_value = enter_key.get();
            let recover = {
                let st = s.clone();
                let req = enter_req.clone();
                move |value: String| {
                    let key = value.trim().to_owned();
                    if !key.is_empty() && !req.pending() {
                        req.start(&st, move |core| async move {
                            Ok(core.recover_with_key(key).await)
                        });
                    }
                }
            };
            sheet_children.push(OutlinedTextField(
                Modifier::new()
                    .fill_max_width()
                    .focus_requester(enter_focus.as_ref().clone()),
                enter_value.clone(),
                {
                    let v = enter_key.clone();
                    let err = enter_error.clone();
                    move |x| {
                        err.set(None);
                        v.set(x)
                    }
                },
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("recovery_key")),
                    placeholder: Some(l10n::text("recovery_key_hint")),
                    keyboard_options: repose_core::KeyboardOptions {
                        ime_action: repose_core::ImeAction::Done,
                        ..repose_core::KeyboardOptions::DEFAULT
                    },
                    on_submit: Some(Rc::new(recover.clone())),
                    shape_radius: Some(sheet_th.shapes.medium),
                    single_line: false,
                    min_lines: 2,
                    max_lines: 4,
                    enabled: !enter_req.pending(),
                    is_error: enter_error.get().is_some(),
                    supporting_text: enter_error.get(),
                    ..Default::default()
                },
            ));
            let enter_pending = enter_req.pending();
            sheet_children.push(Button(
                Modifier::new().fill_max_width(),
                move || recover(enter_key.get()),
                ButtonConfig {
                    enabled: !enter_value.trim().is_empty() && !enter_pending,
                    ..Default::default()
                },
                move || {
                    if enter_pending {
                        Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).child((
                            CircularWavyProgressIndicator(
                                None,
                                CircularWavyProgressIndicatorConfig {
                                    size: Dp(18.0),
                                    color: sheet_th.on_primary,
                                    ..Default::default()
                                },
                            ),
                            Text(l10n::text("recover")),
                        ))
                    } else {
                        Text(l10n::text("recover"))
                    }
                },
            ));
            sheet_children.push(TextButton(
                Modifier::new(),
                {
                    let active = active_sheet.clone();
                    move || active.set(Some(SecuritySheet::Setup { change: true }))
                },
                ButtonConfig {
                    enabled: !enter_pending,
                    ..Default::default()
                },
                || Text(l10n::text("create_new_recovery_key")),
            ));
        }
        Some(SecuritySheet::Setup { change }) => {
            let title_key = if !generated_key.is_empty() {
                "recovery_key_created"
            } else if change {
                "change_recovery_key_title"
            } else {
                "setup_recovery_title"
            };
            sheet_children.push(
                Text(l10n::text(title_key))
                    .type_style(sheet_th.typography.title_large)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_align(TextAlign::Center),
            );
            if !generated_key.is_empty() {
                sheet_children.push(
                    Text(l10n::text("save_recovery_key_warning"))
                        .type_style(sheet_th.typography.body_medium)
                        .color(sheet_th.on_surface_variant)
                        .text_align(TextAlign::Center),
                );
                sheet_children.push(Surface(
                    SurfaceConfig {
                        color: sheet_th.surface_container_highest,
                        shape_radius: sheet_th.shapes.medium,
                        modifier: Modifier::new().fill_max_width(),
                        ..Default::default()
                    },
                    {
                        let key = generated_key.clone();
                        move || {
                            Text(
                                key.chars()
                                    .collect::<Vec<_>>()
                                    .chunks(4)
                                    .map(|chunk| chunk.iter().collect::<String>())
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            )
                            .size(theme().typography.body_large)
                            .font_family("monospace")
                            .text_align(TextAlign::Center)
                            .modifier(Modifier::new().padding(Dp(16.0)))
                            .selectable(|_| {})
                        }
                    },
                ));
                let copied_now = recovery_copied.get();
                sheet_children.push(OutlinedButton(
                    Modifier::new().fill_max_width(),
                    {
                        let key = generated_key.clone();
                        let copied = recovery_copied.clone();
                        move || {
                            if crate::platform::clipboard_write(&key).is_ok() {
                                copied.set(true);
                            }
                        }
                    },
                    ButtonConfig::default(),
                    move || {
                        Row(Modifier::new()
                            .align_items(AlignItems::CENTER)
                            .justify_content(JustifyContent::CENTER)
                            .gap(Dp(8.0)))
                        .child((
                            Icon(if copied_now {
                                Symbols::check
                            } else {
                                Symbols::content_copy
                            })
                            .size(Sp(18.0)),
                            Text(l10n::text(if copied_now { "copied" } else { "copy" })),
                        ))
                    },
                ));
                sheet_children.push(Box(Modifier::new().height(Dp(8.0))));
                sheet_children.push(Button(
                    Modifier::new().fill_max_width(),
                    {
                        let active = active_sheet.clone();
                        let key_text = recovery_key_text.clone();
                        let st = s.clone();
                        let rec_req = rec_req.clone();
                        let backup_req = backup_req.clone();
                        move || {
                            active.set(None);
                            key_text.set(String::new());
                            rec_loaded.set(false);
                            backup_loaded.set(false);
                            rec_req.start(&st, |c| async move { Ok(c.recovery_state()) });
                            backup_req.start(&st, |c| async move {
                                let state = c.backup_state();
                                let exists = c.backup_exists_on_server(true).await;
                                Ok((state, exists))
                            });
                        }
                    },
                    ButtonConfig::default(),
                    || Text(l10n::text("i_have_saved_my_key")),
                ));
            } else if key_working {
                sheet_children.push(
                    Text(l10n::text(if change {
                        "change_recovery_key_instructions"
                    } else {
                        "recovery_key_instructions"
                    }))
                    .type_style(sheet_th.typography.body_medium)
                    .color(sheet_th.on_surface_variant)
                    .text_align(TextAlign::Center),
                );
                sheet_children.push(LinearProgressIndicator(
                    None,
                    LinearProgressIndicatorConfig {
                        modifier: Modifier::new()
                            .fill_max_width()
                            .clip_rounded(sheet_th.shapes.small),
                        ..Default::default()
                    },
                ));
            } else {
                sheet_children.push(
                    Text(l10n::text(if change {
                        "change_recovery_key_instructions"
                    } else {
                        "recovery_key_instructions"
                    }))
                    .type_style(sheet_th.typography.body_medium)
                    .color(sheet_th.on_surface_variant)
                    .text_align(TextAlign::Center),
                );
                sheet_children.push(Button(
                    Modifier::new().fill_max_width(),
                    {
                        let st = s.clone();
                        let req = recovery_key.clone();
                        let check = encrypted_rooms.clone();
                        let changing = recovery_changing.clone();
                        move || {
                            if change {
                                check.start(&st, |core| async move {
                                    core.sdk
                                        .has_encrypted_rooms(web_time::Duration::from_secs(10))
                                        .await
                                        .map_err(|error| {
                                            sages_core::FfiError::Msg(error.to_string())
                                        })
                                });
                            } else {
                                changing.set(false);
                                req.start(
                                    &st,
                                    |core| async move { core.recovery_key(false).await },
                                );
                            }
                        }
                    },
                    ButtonConfig::default(),
                    || {
                        Text(l10n::text(if change {
                            "generate_new_recovery_key"
                        } else {
                            "generate_recovery_key"
                        }))
                    },
                ));
            }
        }
        None => {}
    }
    let security_sheet_view = ModalBottomSheet(
        security_sheet.clone(),
        Modifier::new(),
        Column(
            Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER)
                .gap(Dp(12.0))
                .padding_values(PaddingValues {
                    left: Dp(16.0),
                    right: Dp(16.0),
                    bottom: Dp(24.0),
                    ..PaddingValues::default()
                }),
        )
        .with_children(sheet_children),
        Default::default(),
    );
    let warning = form(
        recovery_warning.clone(),
        l10n::text("change_recovery_key"),
        Text(l10n::text("reset_recovery_encrypted_rooms_warning")),
        button(l10n::text("confirm"), true, {
            let s = s.clone();
            move || {
                recovery_warning.dismiss();
                recovery_changing.set(true);
                recovery_key.start(&s, |core| async move { core.recovery_key(true).await });
            }
        }),
    );
    let rename_value = rename_name.get();
    let rename_save = {
        let st = s.clone();
        let req = rename_req.clone();
        let name = rename_value.clone();
        button(
            l10n::text("save"),
            !name.trim().is_empty() && !rename_req.pending(),
            move || {
                let name = name.clone();
                req.start(&st, move |core| async move {
                    core.rename_own_device(&name).await
                });
            },
        )
    };
    let rename_cancel = {
        let state = rename_state.clone();
        let renaming = renaming.clone();
        TextButton(
            Modifier::new(),
            move || {
                renaming.set(None);
                state.dismiss();
            },
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )
    };
    let rename_dialog = AlertDialog(
        rename_state.clone(),
        Text(l10n::text("rename_device")).size(theme().typography.headline_small),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            rename_value.clone(),
            {
                let v = rename_name.clone();
                move |x| v.set(x)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("device_name")),
                single_line: true,
                ..Default::default()
            },
        ),
        rename_save,
        Some(rename_cancel),
        AlertDialogConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: theme().surface,
            ..Default::default()
        },
    );
    stacked(
        scrolling(
            "security:devices-scroll",
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        bottom: Dp(16.0),
                        ..PaddingValues::default()
                    }),
            )
            .with_children(items),
        ),
        ZStack(Modifier::new().fill_max_size()).child((
            security_sheet_view,
            warning,
            rename_dialog,
        )),
    )
}

fn profile_tab(s: &Rc<Store>, password_dialog: Rc<DialogState>) -> View {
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
            return empty_state(
                Icon(Symbols::cloud_off)
                    .size(Sp(64.0))
                    .color(theme().on_surface_variant.with_alpha_f32(0.6)),
                l10n::text("profile_load_failed"),
                None,
                Some(TextButton(
                    Modifier::new(),
                    move || {
                        f.set(false);
                        l.set(false);
                        let (st, r) = (st.clone(), r.clone());
                        r.start(&st, |c| async move { c.own_profile().await });
                    },
                    ButtonConfig::default(),
                    || Text(l10n::text("retry")),
                )),
            );
        }
        return Center(Modifier::new().fill_max_size())
            .child(CircularWavyProgressIndicator(None, Default::default()));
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
    if matches!(fields.value(), Some(Ok(_))) {
        fields_loaded.set(true);
    }
    let field_dialog = remember_with_key("security:profile-field-dialog", DialogState::new);
    let field_name = remember_with_key("security:profile-field-name", || signal(String::new()));
    let field_value = remember_with_key("security:profile-field-value", || signal(String::new()));
    let editing_field = remember_with_key("security:profile-field-editing", || signal(false));
    let status_dialog = remember_with_key("security:status-dialog", DialogState::new);
    let status_emoji = remember_with_key("security:status-emoji", || signal(String::new()));
    let status_text = remember_with_key("security:status-text", || signal(String::new()));
    let avatar_replace = remember_with_key(format!("security:avatar-replace:{user}"), || {
        signal(None::<Rc<(Vec<u8>, String, String)>>)
    });
    let avatar_remove =
        remember_with_key(format!("security:avatar-remove:{user}"), || signal(false));
    let can_fields = remember_with_key(format!("security:can-fields:{user}"), || signal(false));
    let can_fields_req = remember_with_key(
        format!("security:can-fields-req:{user}"),
        Request::<bool>::new,
    );
    let can_fields_loaded = remember_with_key(format!("security:can-fields-loaded:{user}"), || {
        Cell::new(false)
    });
    load_once(
        &can_fields_loaded,
        &failed,
        &can_fields_req,
        s,
        |c| async move { c.can_set_profile_fields().await },
    );
    if let Some(Ok(value)) = can_fields_req.take() {
        can_fields.set(*value);
        can_fields_loaded.set(true);
    }
    let account_url_req = remember_with_key(
        format!("security:account-url:{user}"),
        Request::<Option<String>>::new,
    );
    let account_url_loaded =
        remember_with_key(format!("security:account-url-loaded:{user}"), || {
            Cell::new(false)
        });
    load_once(
        &account_url_loaded,
        &failed,
        &account_url_req,
        s,
        |c| async move { c.account_management_url().await },
    );
    let account_url = match account_url_req.value() {
        Some(Ok(url)) => (*url).clone(),
        _ => None,
    };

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
    let profile_save_req =
        remember_with_key(format!("security:profile-save:{user}"), Request::<()>::new);
    let field_save_req =
        remember_with_key(format!("security:field-save:{user}"), Request::<()>::new);
    let field_delete_req =
        remember_with_key(format!("security:field-delete:{user}"), Request::<()>::new);
    let status_save_req =
        remember_with_key(format!("security:status-save:{user}"), Request::<()>::new);
    let status_clear_req =
        remember_with_key(format!("security:status-clear:{user}"), Request::<()>::new);
    if let Some(result) = profile_save_req.take() {
        match result {
            Ok(_) => crate::app::show_snackbar(l10n::text("profile_updated")),
            Err(message) => crate::app::show_snackbar(message),
        }
        loaded.set(false);
        fields_loaded.set(false);
    }
    if let Some(result) = field_save_req.take() {
        match result {
            Ok(_) => {
                fields_loaded.set(false);
                field_name.set(String::new());
                field_value.set(String::new());
                field_dialog.dismiss();
            }
            Err(_) => crate::app::show_snackbar(l10n::text("profile_field_was_rejected")),
        }
    }
    if let Some(result) = field_delete_req.take() {
        match result {
            Ok(_) => fields_loaded.set(false),
            Err(_) => crate::app::show_snackbar(l10n::text("profile_field_could_not_be_removed")),
        }
    }
    if let Some(result) = status_save_req.take() {
        match result {
            Ok(_) => {
                loaded.set(false);
                status_dialog.dismiss();
            }
            Err(_) => crate::app::show_snackbar(l10n::text("status_was_rejected")),
        }
    }
    if let Some(result) = status_clear_req.take() {
        match result {
            Ok(_) => loaded.set(false),
            Err(_) => crate::app::show_snackbar(l10n::text("status_could_not_be_cleared")),
        }
    }

    let fields_expanded =
        remember_with_key(format!("security:fields-expanded:{user}"), || signal(false));
    let avatar_menu = remember_with_key(format!("security:avatar-menu:{user}"), MenuState::new);
    let banner_menu = remember_with_key(format!("security:banner-menu:{user}"), MenuState::new);
    let banner_replace = remember_with_key(format!("security:banner-replace:{user}"), || {
        signal(None::<Rc<(Vec<u8>, String, String)>>)
    });
    let banner_remove =
        remember_with_key(format!("security:banner-remove:{user}"), || signal(false));
    let banner_save_req =
        remember_with_key(format!("security:banner-save:{user}"), Request::<()>::new);
    let banner_delete_req =
        remember_with_key(format!("security:banner-delete:{user}"), Request::<()>::new);
    if let Some(result) = banner_save_req.take() {
        match result {
            Ok(_) => {
                banner_replace.set(None);
                fields_loaded.set(false);
                crate::app::show_snackbar(l10n::text("profile_updated"));
            }
            Err(_) => crate::app::show_snackbar(l10n::text("profile_picture_was_rejected")),
        }
    }
    if let Some(result) = banner_delete_req.take() {
        match result {
            Ok(_) => {
                banner_remove.set(false);
                fields_loaded.set(false);
            }
            Err(_) => crate::app::show_snackbar(l10n::text("profile_field_could_not_be_removed")),
        }
    }
    let biography = remember_with_key("security:biography", || signal(String::new()));
    let biography_value = fields.value().and_then(Result::ok).and_then(|list| {
        list.iter()
            .find(|field| field.name == BIOGRAPHY_FIELD)
            .map(|field| field.value.clone())
    });
    let biography_seen = remember_with_key("security:biography-seen", || {
        RefCell::new(None::<Option<String>>)
    });
    if biography_seen.borrow().as_ref() != Some(&biography_value) {
        *biography_seen.borrow_mut() = Some(biography_value.clone());
        biography.set(biography_body(biography_value.as_deref()));
    }
    let biography_dirty =
        biography.get().trim() != biography_body(biography_value.as_deref()).trim();
    let banner_value = fields.value().and_then(Result::ok).and_then(|list| {
        list.iter()
            .find(|field| field.name == BANNER_FIELD)
            .map(|field| field.value.clone())
    });
    let banner_mxc = banner_value.as_deref().and_then(|raw| {
        let value = serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned());
        value.starts_with("mxc://").then_some(value)
    });
    let banner_image: Option<View> = if let Some(replaced) = banner_replace.get() {
        let (bytes, _, path) = &*replaced;
        let preview = remember_with_key(format!("security:banner-preview:{user}:{path}"), || {
            s.create_image_preview(bytes)
        });
        preview.as_ref().as_ref().map(|preview| {
            Image(Modifier::new().fill_max_size(), preview.handle)
                .image_fit(repose_core::ImageFit::Cover)
        })
    } else if !banner_remove.get() {
        banner_mxc.as_deref().and_then(|mxc| {
            let key = format!("{mxc}@1024");
            let handle = s.image_handle(&key).or_else(|| {
                s.request_image(mxc, 1024);
                None
            })?;
            Some(
                Image(Modifier::new().fill_max_size(), handle)
                    .image_fit(repose_core::ImageFit::Cover),
            )
        })
    } else {
        None
    };
    let save_banner = {
        let (st, replace, remove, save_req, delete_req) = (
            s.clone(),
            banner_replace.clone(),
            banner_remove.clone(),
            banner_save_req.clone(),
            banner_delete_req.clone(),
        );
        Rc::new(move || {
            if remove.get() {
                if !delete_req.pending() {
                    delete_req.start(&st, move |c| async move {
                        c.delete_profile_field(BANNER_FIELD.to_owned()).await
                    });
                }
            } else if let Some((bytes, mime, _)) = replace.get().map(|value| (*value).clone()) {
                if !save_req.pending() {
                    save_req.start(&st, move |c| async move {
                        let mxc = c.upload_bytes(bytes, mime).await?;
                        c.set_profile_field(BANNER_FIELD.to_owned(), mxc).await
                    });
                }
            }
        })
    };
    let open_field_dialog = field_dialog.clone();
    let avatar_name = if name_text.trim().is_empty() {
        user.clone()
    } else {
        name_text.clone()
    };
    let preview_url = if avatar_remove.get() || avatar_replace.get().is_some() {
        None
    } else {
        profile.avatar_url.as_deref()
    };
    let replace_now = avatar_replace.get();
    let preview_handle = replace_now.as_ref().and_then(|rc| {
        let (bytes, _mime, path) = &**rc;
        Some(remember_with_key(
            format!("security:avatar-preview:{user}:{path}"),
            || s.create_image_preview(bytes),
        ))
    });
    let avatar_view = if avatar_remove.get() {
        crate::components::avatar::palette_avatar(s, &avatar_name, None, Dp(128.0), &user)
    } else if let Some(guard) = preview_handle.as_ref().and_then(|rc| rc.as_ref().as_ref()) {
        Image(
            Modifier::new()
                .size(Dp(128.0), Dp(128.0))
                .clip_rounded(Dp(64.0)),
            guard.handle,
        )
        .image_fit(repose_core::ImageFit::Cover)
    } else {
        crate::components::avatar::palette_avatar(s, &avatar_name, preview_url, Dp(128.0), &user)
    };
    let avatar_view = if let Some(url) = preview_url {
        let view_store = s.clone();
        let view_url = url.to_string();
        let view_name = avatar_name.clone();
        Box(Modifier::new()
            .clip_rounded(Dp(64.0))
            .clickable()
            .on_click(move || {
                view_store
                    .avatar_viewer
                    .set(Some((view_url.clone(), view_name.clone())));
            }))
        .child(avatar_view)
    } else {
        avatar_view
    };
    let avatar_control = if profile.can_change_avatar {
        let mut entries = Vec::new();
        #[cfg(not(target_family = "wasm"))]
        {
            let replace = avatar_replace.clone();
            let remove = avatar_remove.clone();
            let menu = avatar_menu.clone();
            entries.push(DropdownMenuEntry::Item(
                DropdownMenuItem::new(l10n::text("picker_camera"), move || {
                    menu.dismiss();
                    let replace = replace.clone();
                    let remove = remove.clone();
                    crate::platform::capture_photo(move |paths| {
                        if let Some(path) = paths.into_iter().next() {
                            stage_avatar(&replace, &remove, path);
                        }
                    });
                })
                .leading_icon(
                    Icon(Symbols::photo_camera)
                        .size(Sp(24.0))
                        .color(theme().on_surface_variant),
                ),
            ));
        }
        let replace = avatar_replace.clone();
        let remove = avatar_remove.clone();
        let menu = avatar_menu.clone();
        entries.push(DropdownMenuEntry::Item(
            DropdownMenuItem::new(l10n::text("profile_change_photo"), move || {
                menu.dismiss();
                let replace = replace.clone();
                let remove = remove.clone();
                crate::platform::pick_file(
                    "Images".into(),
                    &["png", "jpg", "jpeg", "webp", "gif"],
                    move |path| stage_avatar(&replace, &remove, path),
                );
            })
            .leading_icon(
                Icon(Symbols::photo_library)
                    .size(Sp(24.0))
                    .color(theme().on_surface_variant),
            ),
        ));
        if profile.avatar_url.is_some() || avatar_replace.get().is_some() {
            let replace = avatar_replace.clone();
            let remove = avatar_remove.clone();
            let menu = avatar_menu.clone();
            entries.push(DropdownMenuEntry::Item(
                DropdownMenuItem::new(l10n::text("profile_remove_photo"), move || {
                    menu.dismiss();
                    remove.set(true);
                    replace.set(None);
                })
                .leading_icon(
                    Icon(Symbols::delete)
                        .size(Sp(24.0))
                        .color(theme().on_surface_variant),
                ),
            ));
        }
        let open = avatar_menu.clone();
        DropdownMenu(
            avatar_menu.clone(),
            Modifier::new(),
            editable_avatar(avatar_view, Dp(128.0), move || open.open()),
            entries,
            Default::default(),
        )
    } else {
        avatar_view
    };
    let has_banner = banner_mxc.is_some() || banner_replace.get().is_some();
    let banner_height = if has_banner { Dp(180.0) } else { Dp(48.0) };
    let banner_control = if can_fields.get() {
        let mut entries = Vec::new();
        {
            let menu = banner_menu.clone();
            let replace = banner_replace.clone();
            let remove = banner_remove.clone();
            entries.push(DropdownMenuEntry::Item(
                DropdownMenuItem::new(l10n::text("profile_banner_set"), move || {
                    menu.dismiss();
                    let replace = replace.clone();
                    let remove = remove.clone();
                    crate::platform::pick_file(
                        "Images".into(),
                        &["png", "jpg", "jpeg", "webp", "gif"],
                        move |path| stage_avatar(&replace, &remove, path),
                    );
                })
                .leading_icon(
                    Icon(Symbols::photo_library)
                        .size(Sp(24.0))
                        .color(theme().on_surface_variant),
                ),
            ));
        }
        if has_banner || banner_remove.get() {
            let menu = banner_menu.clone();
            let replace = banner_replace.clone();
            let remove = banner_remove.clone();
            entries.push(DropdownMenuEntry::Item(
                DropdownMenuItem::new(l10n::text("profile_banner_remove"), move || {
                    menu.dismiss();
                    if replace.get().is_some() {
                        replace.set(None);
                    } else {
                        remove.set(true);
                    }
                })
                .leading_icon(
                    Icon(Symbols::delete)
                        .size(Sp(24.0))
                        .color(theme().on_surface_variant),
                ),
            ));
        }
        let open = banner_menu.clone();
        Some(DropdownMenu(
            banner_menu.clone(),
            Modifier::new(),
            IconButton(
                Icon(Symbols::image)
                    .size(Sp(24.0))
                    .color(theme().on_surface_variant),
                move || open.open(),
                IconButtonConfig::default(),
            ),
            entries,
            Default::default(),
        ))
    } else {
        None
    };
    let mut banner_layers = Vec::new();
    if let Some(image) = banner_image {
        banner_layers.push(image);
        banner_layers.push(
            Box(Modifier::new().fill_max_size().background_brush(
                repose_core::LinearGradient::vertical(
                    Color::TRANSPARENT,
                    theme().surface_container_low,
                ),
            ))
            .child(Box(Modifier::new())),
        );
    }
    if let Some(control) = banner_control {
        banner_layers.push(Box(Modifier::new().padding(Dp(8.0))).child(control));
    }
    let mut items = vec![
        Box(Modifier::new()
            .fill_max_width()
            .height(banner_height)
            .content_alignment(Alignment::TopEnd))
        .with_children(banner_layers),
        Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    top: Dp(8.0),
                    ..PaddingValues::default()
                })
                .align_items(AlignItems::CENTER)
                .gap(Dp(8.0)),
        )
        .child((
            avatar_control,
            Text(user.clone())
                .size(theme().typography.body_small)
                .color(theme().on_surface_variant)
                .max_lines(1)
                .overflow_ellipsize(),
        )),
        Box(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                ..PaddingValues::default()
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
                placeholder: Some(l10n::text("profile_display_name_placeholder")),
                single_line: true,
                enabled: profile.can_change_display_name,
                ..Default::default()
            },
        )),
    ];
    if can_fields.get() {
        items.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    left: Dp(16.0),
                    right: Dp(16.0),
                    ..PaddingValues::default()
                }))
            .child(OutlinedTextField(
                Modifier::new().fill_max_width(),
                biography.get(),
                {
                    let biography = biography.clone();
                    move |value| biography.set(value)
                },
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("profile_biography")),
                    min_lines: 2,
                    max_lines: 6,
                    ..Default::default()
                },
            )),
        );
    }
    let save_enabled = name_text.trim() != profile.display_name.clone().unwrap_or_default().trim()
        || avatar_replace.get().is_some()
        || avatar_remove.get()
        || biography_dirty
        || banner_replace.get().is_some()
        || banner_remove.get();
    let save_banner_for_button = save_banner.clone();
    items.push(
        Box(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                ..PaddingValues::default()
            }))
        .child(Button(
            Modifier::new().fill_max_width(),
            {
                let st = s.clone();
                let n = name.clone();
                let replace = avatar_replace.clone();
                let remove = avatar_remove.clone();
                let save_req = profile_save_req.clone();
                let current_name = profile.display_name.clone().unwrap_or_default();
                let bio_text = biography.clone();
                let bio_has = biography_value.is_some();
                let bio_dirty = biography_dirty;
                let bio_current = biography_body(biography_value.as_deref());
                move || {
                    if save_req.pending() {
                        return;
                    }
                    let value = if n.get().trim().is_empty() {
                        None
                    } else {
                        Some(n.get())
                    };
                    let name_changed = value
                        .as_ref()
                        .is_some_and(|value| value.trim() != current_name.trim());
                    let replace_value = replace.get().map(|value| (*value).clone());
                    let remove_flag = remove.get();
                    let bio_value = bio_text.get().trim().to_owned();
                    let bio_changed = bio_dirty && bio_value != bio_current.trim();
                    save_req.start(&st, move |c| async move {
                        let fallback = |error: &sages_core::FfiError, key: &str| {
                            let message = error.to_string();
                            if message.trim().is_empty() {
                                l10n::text(key)
                            } else {
                                message
                            }
                        };
                        let mut failures: Vec<String> = Vec::new();
                        if name_changed {
                            if let Err(error) = c.set_display_name(value.clone()).await {
                                failures.push(fallback(&error, "display_name_was_rejected"));
                            }
                        }
                        if remove_flag {
                            if let Err(error) = c.remove_avatar().await {
                                failures
                                    .push(fallback(&error, "profile_picture_could_not_be_removed"));
                            }
                        } else if let Some((bytes, mime, _path)) = replace_value {
                            if let Err(error) = c.set_avatar(bytes, mime).await {
                                failures.push(fallback(&error, "profile_picture_was_rejected"));
                            }
                        }
                        if bio_changed {
                            if bio_value.is_empty() {
                                if bio_has {
                                    if let Err(error) =
                                        c.delete_profile_field(BIOGRAPHY_FIELD.to_owned()).await
                                    {
                                        failures.push(fallback(
                                            &error,
                                            "profile_field_could_not_be_removed",
                                        ));
                                    }
                                }
                            } else if let Err(error) = c
                                .set_profile_field(
                                    BIOGRAPHY_FIELD.to_owned(),
                                    biography_json(&bio_value),
                                )
                                .await
                            {
                                failures.push(fallback(&error, "profile_field_was_rejected"));
                            }
                        }
                        match failures.into_iter().next() {
                            Some(failure) => Err(sages_core::FfiError::Msg(failure)),
                            None => Ok(()),
                        }
                    });
                    save_banner_for_button();
                    replace.set(None);
                    remove.set(false);
                }
            },
            ButtonConfig {
                enabled: save_enabled && !profile_save_req.pending(),
                ..Default::default()
            },
            || Text(l10n::text("save")),
        )),
    );
    let status_snapshot = status.borrow().clone();
    let status_line = {
        let (e, t) = &status_snapshot;
        if e.is_empty() && t.is_empty() {
            l10n::text("status_not_set")
        } else {
            format!("{e} {t}").trim().to_string()
        }
    };
    let open_status = {
        let dialog = status_dialog.clone();
        let emoji = status_emoji.clone();
        let text = status_text.clone();
        Rc::new(move || {
            emoji.set(status_snapshot.0.clone());
            text.set(status_snapshot.1.clone());
            dialog.show();
        })
    };
    let mut status_trailing: Vec<View> = Vec::new();
    if !status_line.is_empty() && status_line != l10n::text("status_not_set") {
        let st = s.clone();
        let clear_req = status_clear_req.clone();
        status_trailing.push(TextButton(
            Modifier::new(),
            move || {
                clear_req.start(&st, |c| async move { c.clear_user_status().await });
            },
            ButtonConfig::default(),
            || Text(l10n::text("clear_status")),
        ));
    }
    status_trailing.push(IconButton(
        Icon(Symbols::edit).size(Sp(24.0)),
        {
            let open = open_status.clone();
            move || open()
        },
        IconButtonConfig::default(),
    ));
    if can_fields.get() {
        let status_set = !status_line.is_empty() && status_line != l10n::text("status_not_set");
        let open_status = open_status.clone();
        let mut headline_children = vec![
            Text(status_line.clone())
                .size(theme().typography.body_large)
                .color(if status_set {
                    theme().on_surface
                } else {
                    theme().on_surface_variant
                })
                .max_lines(1)
                .overflow_ellipsize(),
        ];
        if profile.call_joined_ts_ms.is_some() {
            headline_children.push(
                Box(Modifier::new()
                    .background(theme().primary.with_alpha_f32(0.12))
                    .clip_rounded(Dp(8.0))
                    .padding_values(PaddingValues {
                        left: Dp(6.0),
                        right: Dp(6.0),
                        top: Dp(2.0),
                        bottom: Dp(2.0),
                    }))
                .child(
                    Text(l10n::text("in_call_chip"))
                        .size(theme().typography.label_small)
                        .color(theme().primary),
                ),
            );
        }
        let trailing_row = status_trailing;
        items.push(
            Row(Modifier::new()
                .fill_max_width()
                .min_height(Dp(72.0))
                .padding_values(PaddingValues {
                    left: Dp(16.0),
                    right: Dp(16.0),
                    top: Dp(8.0),
                    bottom: Dp(8.0),
                })
                .align_items(AlignItems::CENTER)
                .indication(ripple(RippleConfig::default()))
                .clickable()
                .on_click(move || open_status()))
            .child((
                Box(Modifier::new().padding_values(PaddingValues {
                    right: Dp(12.0),
                    ..PaddingValues::default()
                }))
                .child(
                    Icon(Symbols::tag)
                        .size(Sp(24.0))
                        .color(theme().on_surface_variant),
                ),
                Column(
                    Modifier::new()
                        .weight(1.0)
                        .justify_content(JustifyContent::CENTER),
                )
                .child((
                    Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0)))
                        .with_children(headline_children),
                    Text(l10n::text("profile_status"))
                        .size(theme().typography.body_medium)
                        .color(theme().on_surface_variant),
                )),
                Box(Modifier::new().padding_values(PaddingValues {
                    left: Dp(12.0),
                    ..PaddingValues::default()
                }))
                .child(
                    Row(Modifier::new().align_items(AlignItems::CENTER))
                        .with_children(trailing_row),
                ),
            )),
        );
    }
    if can_fields.get() {
        let other_fields: Vec<ProfileField> = fields
            .value()
            .and_then(Result::ok)
            .map(|list| {
                list.iter()
                    .filter(|field| field.name != BIOGRAPHY_FIELD && field.name != BANNER_FIELD)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let expanded = fields_expanded.get();
        items.push(ListItem(
            l10n::text("profile_fields"),
            Some(other_fields.len().to_string()),
            None,
            Some(
                Icon(Symbols::tag)
                    .size(Sp(24.0))
                    .color(theme().on_surface_variant),
            ),
            Some(
                Icon(if expanded {
                    Symbols::expand_less
                } else {
                    Symbols::expand_more
                })
                .size(Sp(24.0))
                .color(theme().on_surface_variant),
            ),
            Some(Rc::new({
                let expanded = fields_expanded.clone();
                move || expanded.set(!expanded.get())
            })),
            None,
            Default::default(),
        ));
        if expanded {
            items.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        ..PaddingValues::default()
                    })
                    .justify_content(JustifyContent::END))
                .child(TextButton(
                    Modifier::new(),
                    {
                        let dialog = open_field_dialog.clone();
                        move || dialog.show()
                    },
                    ButtonConfig::default(),
                    || {
                        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER))
                            .child((Icon(Symbols::add).size(Sp(24.0)), Text(l10n::text("add"))))
                    },
                )),
            );
            for f in other_fields {
                let (n, v) = (f.name.clone(), f.value.clone());
                let (name, value, dialog, editing) = (
                    field_name.clone(),
                    field_value.clone(),
                    field_dialog.clone(),
                    editing_field.clone(),
                );
                let edit_name = n.clone();
                items.push(ListItem(
                    if f.name == "m.tz" {
                        l10n::text("time_zone")
                    } else {
                        f.name.clone()
                    },
                    Some(f.value.clone()),
                    None,
                    None,
                    Some(
                        Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(vec![
                            IconButton(
                                Icon(Symbols::edit).size(Sp(24.0)),
                                move || {
                                    name.set(edit_name.clone());
                                    value.set(v.clone());
                                    editing.set(true);
                                    dialog.show();
                                },
                                IconButtonConfig::default(),
                            ),
                            IconButton(
                                Icon(Symbols::delete).size(Sp(24.0)),
                                {
                                    let st = s.clone();
                                    let del_req = field_delete_req.clone();
                                    let field_name = n.clone();
                                    move || {
                                        let value = field_name.clone();
                                        del_req.start(&st, move |c| async move {
                                            c.delete_profile_field(value).await
                                        });
                                    }
                                },
                                IconButtonConfig::default(),
                            ),
                        ]),
                    ),
                    None,
                    None,
                    ListItemConfig {
                        supporting_max_lines: Some(2),
                        supporting_ellipsis: true,
                        ..Default::default()
                    },
                ));
            }
        }
    }
    items.push(
        Column(Modifier::new().fill_max_width()).child((
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(PaddingValues {
                    top: Dp(8.0),
                    bottom: Dp(8.0),
                    ..PaddingValues::default()
                }))
            .child(HorizontalDivider(Default::default())),
            ListItem(
                l10n::text("change_password"),
                Some(l10n::text("change_password_description")),
                None,
                Some(Icon(Symbols::lock).size(Sp(24.0))),
                None,
                Some(Rc::new(move || password_dialog.show())),
                None,
                Default::default(),
            ),
        )),
    );
    if let Some(url) = account_url.filter(|url| !url.is_empty()) {
        items.push(ListItem(
            l10n::text("manage_account"),
            None,
            None,
            Some(
                Icon(Symbols::open_in_new)
                    .size(Sp(24.0))
                    .color(theme().on_surface_variant),
            ),
            None,
            Some(Rc::new(move || {
                let _ = crate::platform::open_url(&url);
            })),
            None,
            Default::default(),
        ));
    }
    items.push(
        Text(l10n::text("ignored_users"))
            .size(theme().typography.title_small)
            .font_weight(FontWeight::SEMI_BOLD)
            .color(theme().primary)
            .modifier(Modifier::new().padding_values(PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp(16.0),
                ..PaddingValues::default()
            })),
    );
    if let Some(Ok(list)) = ignored.value() {
        if list.is_empty() {
            items.push(
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding_values(PaddingValues {
                            left: Dp(16.0),
                            right: Dp(16.0),
                            ..PaddingValues::default()
                        })
                        .gap(Dp(4.0)),
                )
                .child((
                    Text(l10n::text("no_ignored_users")).size(theme().typography.body_medium),
                    Text(l10n::text("ignored_users_subtitle"))
                        .size(theme().typography.body_small)
                        .color(theme().on_surface_variant),
                )),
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
                            crate::store::spawn_detached(async move {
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
    let save_field = {
        let (st, name, value) = (s.clone(), field_name.clone(), field_value.clone());
        let save_req = field_save_req.clone();
        Button(
            Modifier::new(),
            move || {
                let n = name.get();
                let v = value.get();
                if n.trim().is_empty() || v.is_empty() || save_req.pending() {
                    return;
                }
                save_req.start(&st, move |c| async move { c.set_profile_field(n, v).await });
            },
            ButtonConfig {
                enabled: !field_name.get().trim().is_empty() && !field_value.get().is_empty(),
                ..Default::default()
            },
            || Text(l10n::text("save")),
        )
    };
    let name_value = field_name.get();
    let value_value = field_value.get();
    let is_editing = editing_field.get();
    let field_dialog_view = Dialog(
        field_dialog.clone(),
        Modifier::new(),
        DialogProperties {
            max_width: Some(Dp(560.0)),
            use_platform_default_width: false,
            ..Default::default()
        },
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().min_width(Dp(280.0)).padding(Dp(24.0)),
                ..Default::default()
            },
            move || {
                let mut children: Vec<View> = vec![
                    Text(l10n::text(if is_editing {
                        "edit_profile_field"
                    } else {
                        "add_profile_field"
                    }))
                    .size(theme().typography.headline_small)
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
                            enabled: !is_editing,
                            ..Default::default()
                        },
                    ),
                ];
                if !is_editing && name_value.trim().is_empty() {
                    let name = field_name.clone();
                    children.push(TextButton(
                        Modifier::new().align_self(AlignSelf::START),
                        move || name.set(l10n::text("time_zone")),
                        ButtonConfig::default(),
                        || Text(l10n::text("time_zone")),
                    ));
                }
                children.push(OutlinedTextField(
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
                ));
                children.push(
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
                        save_field.clone(),
                    )),
                );
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).with_children(children)
            },
        ),
    );
    let status_emoji_value = status_emoji.get();
    let status_text_value = status_text.get();
    let save_status = {
        let (st, emoji, text) = (s.clone(), status_emoji.clone(), status_text.clone());
        let save_req = status_save_req.clone();
        Button(
            Modifier::new(),
            move || {
                let e = emoji.get();
                let t = text.get();
                let e = e.trim();
                let t = t.trim();
                if e.is_empty() || t.is_empty() || save_req.pending() {
                    return;
                }
                if e.len() > 32 || t.len() > 256 {
                    crate::app::show_snackbar(l10n::text("status_too_long"));
                    return;
                }
                let (e, t) = (e.to_owned(), t.to_owned());
                save_req.start(&st, move |c| async move { c.set_user_status(e, t).await });
            },
            ButtonConfig {
                enabled: !status_emoji.get().trim().is_empty()
                    && !status_text.get().trim().is_empty(),
                ..Default::default()
            },
            || Text(l10n::text("save")),
        )
    };
    let status_dialog_view = Dialog(
        status_dialog.clone(),
        Modifier::new(),
        DialogProperties {
            max_width: Some(Dp(560.0)),
            use_platform_default_width: false,
            ..Default::default()
        },
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().min_width(Dp(280.0)).padding(Dp(24.0)),
                ..Default::default()
            },
            move || {
                let cancel_state = status_dialog.clone();
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Text(l10n::text("edit_status"))
                        .size(theme().typography.headline_small)
                        .font_weight(FontWeight::SEMI_BOLD),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        status_emoji_value.clone(),
                        {
                            let v = status_emoji.clone();
                            move |x| v.set(x)
                        },
                        OutlinedTextFieldConfig {
                            placeholder: Some(l10n::text("status_placeholder_emoji")),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        status_text_value.clone(),
                        {
                            let v = status_text.clone();
                            move |x| v.set(x)
                        },
                        OutlinedTextFieldConfig {
                            placeholder: Some(l10n::text("status_placeholder_text")),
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
                            move || cancel_state.dismiss(),
                            ButtonConfig::default(),
                            || Text(l10n::text("cancel")),
                        ),
                        save_status.clone(),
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
                    .padding_values(PaddingValues {
                        bottom: Dp(16.0),
                        ..PaddingValues::default()
                    })
                    .gap(Dp(12.0)),
            )
            .with_children(items),
        ),
        ZStack(Modifier::new().fill_max_size()).child((field_dialog_view, status_dialog_view)),
    )
}

fn search_icon_motion(key: &str) -> AnimatedVisibilityConfig {
    AnimatedVisibilityConfig {
        key: key.into(),
        enter: EnterTransition::fade_in()
            + EnterTransition::scale_in(0.6)
            + EnterTransition::expand_horizontally(),
        exit: ExitTransition::fade_out()
            + ExitTransition::scale_out(0.6)
            + ExitTransition::shrink_horizontally(),
        ..Default::default()
    }
}

fn toolbar_action_motion(key: &str) -> AnimatedVisibilityConfig {
    AnimatedVisibilityConfig {
        key: key.into(),
        enter: EnterTransition::fade_in() + EnterTransition::expand_horizontally(),
        exit: ExitTransition::fade_out() + ExitTransition::shrink_horizontally(),
        ..Default::default()
    }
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
    let suggestions = remember_with_key(
        "security:verify-suggestions",
        Request::<Vec<DirectoryUser>>::new,
    );
    let suggestion_list = remember_with_key("security:verify-suggestions-list", || {
        RefCell::new(Vec::<DirectoryUser>::new())
    });
    let last_suggest_query = remember_with_key("security:verify-suggest-query", || {
        RefCell::new(String::new())
    });
    let open_verify: Rc<dyn Fn()> = Rc::new({
        let state = verify_state.clone();
        move || state.show()
    });
    let tabs = surface_tabs(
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
        repose_material::material3::PrimaryTabRow,
    );
    let mut actions = Vec::new();
    if !store.settings.get().show_switch_account_button {
        let store = store.clone();
        actions.push(AnimatedVisibility(
            !searching,
            icon_button(Symbols::switch_account, move || {
                store.account_switcher_open.set(true)
            })
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("account"))),
            toolbar_action_motion("security_account_action"),
        ));
    }
    let search_open_icon = search_open.clone();
    actions.push(AnimatedVisibility(
        selected == 2 && !searching,
        icon_button(Symbols::search, move || search_open_icon.set(true))
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("search_settings"))),
        search_icon_motion("security_search_action"),
    ));
    let title_search = search.clone();
    let title = AnimatedContent(
        searching,
        move |searching| {
            let content = if searching {
                settings_search_field(title_search.clone())
            } else {
                Text(l10n::text("security_settings"))
                    .size(theme().typography.title_large)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .max_lines(1)
                    .overflow_ellipsize()
            };
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(48.0))
                .align_items(AlignItems::CENTER))
            .child(content)
        },
        AnimatedContentConfig {
            key: "security_search_title".into(),
            ..Default::default()
        },
    );
    let back_store = store.clone();
    let bar = TopAppBar(
        title,
        None,
        Some(
            icon_button(Symbols::arrow_back, move || {
                if searching {
                    search_open.set(false);
                    search.set(String::new());
                } else {
                    back_store.pop_route();
                }
            })
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("back"))),
        ),
        actions,
        TopAppBarConfig {
            colors: screen_app_bar_colors(),
            ..Default::default()
        },
    );
    let tabs = AnimatedVisibility(
        !searching,
        tabs,
        AnimatedVisibilityConfig {
            key: "security_tabs".into(),
            enter: EnterTransition::fade_in() + EnterTransition::expand_vertically(),
            exit: ExitTransition::fade_out() + ExitTransition::shrink_vertically(),
            ..Default::default()
        },
    );
    let header = Column(Modifier::new().fill_max_width()).child((bar, tabs));
    let content_store = store.clone();
    let content_verify = open_verify.clone();
    let content_grant = grant.clone();
    let content_query = query.clone();
    let password_dialog = remember_with_key("security:password-dialog", DialogState::new);
    let profile_password_dialog = password_dialog.clone();
    let content = AnimatedContent(
        selected,
        move |selected| match selected {
            0 => devices_tab(
                &content_store,
                content_verify.clone(),
                content_grant.clone(),
            ),
            1 => profile_tab(&content_store, profile_password_dialog.clone()),
            _ => super::settings::settings_content(content_store.clone(), content_query.clone()),
        },
        AnimatedContentConfig {
            key: "security_tab_content".into(),
            ..Default::default()
        },
    );
    let id = verify_id.get();
    if let Some(Ok(list)) = suggestions.take() {
        *suggestion_list.borrow_mut() = (*list).clone();
    }
    if id != *last_suggest_query.borrow() {
        *last_suggest_query.borrow_mut() = id.clone();
        if !id.trim().is_empty() {
            let term = id.clone();
            let _ = suggestions.start(
                &store,
                |core| async move { core.search_users(term, 10).await },
            );
        }
    }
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
    let field = OutlinedTextField(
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
    let mut body_children: Vec<View> = vec![field];
    let matches = suggestion_list.borrow().clone();
    if !matches.is_empty() {
        body_children.push(
            Text(l10n::text("people_on_your_server"))
                .size(theme().typography.label_medium)
                .color(theme().primary)
                .modifier(Modifier::new().padding(Dp(4.0))),
        );
        for user in matches {
            let set = verify_id.clone();
            let user_id = user.user_id.clone();
            let display = user.display_name.unwrap_or_else(|| user.user_id.clone());
            let pic = crate::components::avatar::avatar(
                &store,
                &display,
                user.avatar_url.as_deref(),
                Dp(28.0),
                theme().primary_container,
                theme().on_primary_container,
            );
            body_children.push(ListItem(
                display,
                Some(user.user_id),
                None,
                Some(pic),
                None,
                Some(Rc::new(move || set.set(user_id.clone()))),
                None,
                ListItemConfig {
                    two_line_height: Dp(44.0),
                    horizontal_padding: Dp(12.0),
                    ..Default::default()
                },
            ));
        }
    }
    let body = Column(Modifier::new().fill_max_width().gap(Dp(4.0))).with_children(body_children);
    let verify_dialog = Dialog(
        verify_state.clone(),
        Modifier::new(),
        DialogProperties {
            max_width: Some(Dp(560.0)),
            use_platform_default_width: false,
            ..Default::default()
        },
        Surface(
            SurfaceConfig {
                color: theme().surface_container_high,
                shape_radius: Dp(24.0),
                modifier: Modifier::new().min_width(Dp(280.0)).padding(Dp(24.0)),
                ..Default::default()
            },
            move || {
                let cancel_state = verify_state.clone();
                Column(Modifier::new().fill_max_width().gap(Dp(12.0))).child((
                    Column(
                        Modifier::new()
                            .fill_max_width()
                            .gap(Dp(12.0))
                            .align_items(AlignItems::CENTER),
                    )
                    .child((
                        Icon(Symbols::verified_user_filled)
                            .size(Sp(24.0))
                            .color(theme().on_surface_variant),
                        Text(l10n::text("verify_user"))
                            .size(theme().typography.headline_small)
                            .font_weight(FontWeight::BOLD),
                    )),
                    body.clone(),
                    Row(Modifier::new()
                        .fill_max_width()
                        .gap(Dp(8.0))
                        .justify_content(JustifyContent::FLEX_END))
                    .child((
                        TextButton(
                            Modifier::new(),
                            move || cancel_state.dismiss(),
                            ButtonConfig::default(),
                            || Text(l10n::text("cancel")),
                        ),
                        confirm.clone(),
                    )),
                ))
            },
        ),
    );
    let account_switcher = remember_with_key("security:account-switcher", SheetState::modal);
    crate::components::sheets::sync_sheet_request(
        &account_switcher,
        store.account_switcher_open.get(),
        || {
            store.account_switcher_open.set(false);
        },
    );
    let mut overlays = vec![
        crate::components::avatar::avatar_viewer_overlay(store.clone()),
        verify_dialog,
        crate::components::password_change::dialog(store.clone(), password_dialog),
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
    let frame = screen_page(header, content, None);
    stacked(
        frame,
        ZStack(Modifier::new().fill_max_size()).with_children(overlays),
    )
}

fn settings_search_field(query: Rc<Signal<String>>) -> View {
    let state = remember_with_key("security:search-field-state", || {
        RefCell::new(TextFieldState::new())
    });
    let focus = remember_with_key(
        "security:search-focus",
        repose_core::runtime::FocusRequester::new,
    );
    repose_core::timer::scoped_delay(web_time::Duration::from_millis(250), {
        let focus = focus.clone();
        move || focus.request_focus()
    });
    let value = query.get();
    state.borrow_mut().apply_controlled_value(&value);
    let change_query = query.clone();
    let clear_query = query.clone();
    let mut children = vec![
        Box(Modifier::new().weight(1.0)).child(
            BasicTextField(
                state,
                Modifier::new()
                    .fill_max_width()
                    .focus_requester(focus.as_ref().clone()),
                l10n::text("search_settings"),
                repose_ui::TextFieldConfig {
                    on_change: Some(Rc::new(move |text| change_query.set(text))),
                    text_style: repose_core::TextStyle {
                        font_size: theme().typography.title_medium.font_size,
                        font_weight: Some(FontWeight::MEDIUM.0),
                        ..Default::default()
                    },
                    line_limits: repose_core::TextFieldLineLimits::SingleLine,
                    keyboard_options: repose_core::KeyboardOptions {
                        ime_action: repose_core::ImeAction::Search,
                        ..repose_core::KeyboardOptions::DEFAULT
                    },
                    ..Default::default()
                },
            )
            .size(theme().typography.title_medium)
            .color(if value.is_empty() {
                theme().on_surface_variant
            } else {
                theme().on_surface
            }),
        ),
    ];
    if !value.is_empty() {
        children.push(
            icon_button(Symbols::close, move || clear_query.set(String::new()))
                .semantics(Semantics::new(Role::Button).with_label(l10n::text("clear_search"))),
        );
    }
    Row(Modifier::new()
        .fill_max_width()
        .align_items(AlignItems::CENTER))
    .with_children(children)
}

#[derive(Clone, PartialEq)]
enum VerifyPhase {
    Preparing,
    Requested,
    Waiting,
    Emojis,
    Confirmed,
    Done,
    Failed,
    Cancelled,
}

fn verification_sheet(s: &Rc<Store>, v: &crate::store::Verification) -> View {
    let state = remember_with_key("security:verification-dialog", DialogState::new);
    state.show();

    let (phase, emojis, other_user, other_device, error) = match &v.phase {
        Some(VerifEvent::KeysExchanged {
            emojis,
            other_user,
            other_device,
        }) => (
            VerifyPhase::Emojis,
            emojis.iter().map(|e| e.symbol.clone()).collect::<Vec<_>>(),
            other_user.clone(),
            other_device.clone(),
            None,
        ),
        Some(VerifEvent::Requested { .. }) => (
            VerifyPhase::Requested,
            Vec::new(),
            String::new(),
            String::new(),
            None,
        ),
        Some(VerifEvent::Ready | VerifEvent::SasStarted) => (
            VerifyPhase::Waiting,
            Vec::new(),
            String::new(),
            String::new(),
            None,
        ),
        Some(VerifEvent::Confirmed) => (
            VerifyPhase::Confirmed,
            Vec::new(),
            String::new(),
            String::new(),
            None,
        ),
        Some(VerifEvent::Done) => (
            VerifyPhase::Done,
            Vec::new(),
            String::new(),
            String::new(),
            None,
        ),
        Some(VerifEvent::Cancelled { reason }) => (
            VerifyPhase::Cancelled,
            Vec::new(),
            String::new(),
            String::new(),
            Some(reason.clone()),
        ),
        Some(VerifEvent::Error { message }) => (
            VerifyPhase::Failed,
            Vec::new(),
            String::new(),
            String::new(),
            Some(message.clone()),
        ),
        None => (
            VerifyPhase::Preparing,
            Vec::new(),
            String::new(),
            String::new(),
            None,
        ),
    };

    let respond = {
        let st = s.clone();
        let (user, flow) = (v.user.clone(), v.flow.clone());
        Rc::new(move |matches: bool, action: &'static str| {
            let _ = st.commands.send(Command::RespondSas {
                user: user.clone(),
                flow: flow.clone(),
                matches,
                action,
            });
            if action == "cancel" {
                st.verification.set(None);
            }
        })
    };
    let dismissable = matches!(
        phase,
        VerifyPhase::Done | VerifyPhase::Failed | VerifyPhase::Cancelled
    );
    let on_dismiss = {
        let respond = respond.clone();
        Rc::new(move || respond(false, "cancel"))
    };

    let incoming = v.incoming;
    let phase_content = AnimatedContent(
        phase.clone(),
        move |current| verification_phase_content(&current, &emojis, incoming),
        AnimatedContentConfig {
            key: "verification_phase".into(),
            ..Default::default()
        },
    );

    let accept = {
        let respond = respond.clone();
        Button(
            Modifier::new().weight(1.0),
            move || respond(false, "cancel"),
            ButtonConfig::default(),
            || Text(l10n::text("reject")),
        )
    };
    let confirm = {
        let respond = respond.clone();
        Button(
            Modifier::new().weight(1.0),
            move || respond(true, "accept"),
            ButtonConfig::default(),
            || Text(l10n::text("accept")),
        )
    };
    let no_match = {
        let respond = respond.clone();
        OutlinedButton(
            Modifier::new().weight(1.0),
            move || respond(false, "cancel"),
            ButtonConfig::default(),
            || Text(l10n::text("they_dont_match")),
        )
    };
    let they_match = {
        let respond = respond.clone();
        Button(
            Modifier::new().weight(1.0),
            move || respond(true, "confirm"),
            ButtonConfig::default(),
            || Text(l10n::text("they_match")),
        )
    };
    let action = |label: &str, filled: bool, click: Rc<dyn Fn()>| {
        let modifier = Modifier::new().fill_max_width();
        if filled {
            Button(
                modifier,
                move || click(),
                ButtonConfig::default(),
                move || Text(l10n::text(label)),
            )
        } else {
            OutlinedButton(
                modifier,
                move || click(),
                ButtonConfig::default(),
                move || Text(l10n::text(label)),
            )
        }
    };
    let cancel = {
        let respond = respond.clone();
        Rc::new(move || respond(false, "cancel"))
    };
    let dismiss = {
        let st = s.clone();
        Rc::new(move || st.verification.set(None))
    };
    let actions = match phase {
        VerifyPhase::Requested if incoming => {
            Row(Modifier::new().fill_max_width().gap(Dp(8.0))).child((accept, confirm))
        }
        VerifyPhase::Requested => action("cancel", false, cancel),
        VerifyPhase::Emojis => {
            Row(Modifier::new().fill_max_width().gap(Dp(8.0))).child((no_match, they_match))
        }
        VerifyPhase::Done => action("close", true, dismiss),
        VerifyPhase::Failed | VerifyPhase::Cancelled => action("close", false, dismiss),
        _ => action("cancel", false, cancel),
    };

    let identity_user = if other_user.is_empty() {
        v.user.clone()
    } else {
        other_user
    };
    let identity_device = if other_device.is_empty() {
        v.device.clone().unwrap_or_default()
    } else {
        other_device
    };
    let identity = if !identity_user.is_empty() || !identity_device.is_empty() {
        Surface(
            SurfaceConfig {
                color: theme().secondary_container,
                shape_radius: theme().shapes.small,
                ..Default::default()
            },
            move || {
                Text(format!("{} • {}", identity_user, identity_device))
                    .size(theme().typography.label_medium)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp(6.0),
                        bottom: Dp(6.0),
                    }))
            },
        )
    } else {
        // KeysExchanged carries the other user/device; fall back to the flow's user.
        Surface(
            SurfaceConfig {
                color: theme().secondary_container,
                shape_radius: theme().shapes.small,
                ..Default::default()
            },
            move || {
                Text(v.user.clone())
                    .size(theme().typography.label_medium)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp(6.0),
                        bottom: Dp(6.0),
                    }))
            },
        )
    };

    let error_banner = error.as_ref().map(|message| {
        let message = message.clone();
        Surface(
            SurfaceConfig {
                color: theme().error_container,
                shape_radius: theme().shapes.small,
                ..Default::default()
            },
            move || {
                Text(message.clone())
                    .size(theme().typography.body_medium)
                    .color(theme().on_error_container)
                    .text_align(TextAlign::Center)
                    .modifier(Modifier::new().padding(Dp(16.0)))
            },
        )
    });

    Dialog(
        state,
        Modifier::new().fill_max_width(),
        DialogProperties {
            max_width: Some(Dp(720.0)),
            use_platform_default_width: false,
            dismiss_on_click_outside: dismissable,
            dismiss_on_back_press: dismissable,
            on_dismiss_request: Some(on_dismiss),
            ..Default::default()
        },
        Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width(),
                color: theme().surface,
                shape_radius: theme().shapes.extra_large,
                ..Default::default()
            },
            move || {
                let mut children: Vec<View> = vec![
                    Icon(Symbols::verified_user_filled)
                        .size(Sp(48.0))
                        .color(theme().primary),
                    Text(l10n::text("verify_device"))
                        .size(theme().typography.headline_small)
                        .font_weight(FontWeight::BOLD)
                        .font_family(crate::theme::FONT_GOOGLE_SANS_FLEX),
                    identity.clone(),
                    phase_content.clone(),
                ];
                if let Some(banner) = &error_banner {
                    children.push(banner.clone());
                }
                children.push(actions.clone());
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding(Dp(24.0))
                        .gap(Dp(16.0))
                        .align_items(AlignItems::CENTER),
                )
                .with_children(children)
            },
        ),
    )
}

fn verification_phase_content(phase: &VerifyPhase, emojis: &[String], incoming: bool) -> View {
    let th = theme();
    let centered = |content: View| {
        Column(
            Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER)
                .gap(Dp(8.0)),
        )
        .child(content)
    };
    match phase {
        VerifyPhase::Preparing => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                CircularProgressIndicator(None, Default::default()),
                Text(l10n::text("preparing_verification")),
            )),
        ),
        VerifyPhase::Requested if incoming => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                Text(l10n::text("verification_request_received"))
                    .type_style(th.typography.body_large)
                    .text_align(TextAlign::Center),
                Text(l10n::text("accept_to_continue_with_emoji_verification"))
                    .type_style(th.typography.body_medium)
                    .color(th.on_surface_variant)
                    .text_align(TextAlign::Center),
            )),
        ),
        VerifyPhase::Requested => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                CircularProgressIndicator(None, Default::default()),
                Text(l10n::text("waiting_for_acceptance")).text_align(TextAlign::Center),
            )),
        ),
        VerifyPhase::Waiting => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                CircularProgressIndicator(None, Default::default()),
                Text(l10n::text("waiting_for_the_other_device")).text_align(TextAlign::Center),
            )),
        ),
        VerifyPhase::Confirmed => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                CircularProgressIndicator(None, Default::default()),
                Text(l10n::text("confirmed_finishing")).text_align(TextAlign::Center),
            )),
        ),
        VerifyPhase::Emojis => {
            let mut rows = Vec::new();
            for chunk in emojis.chunks(4) {
                let mut tiles = Vec::new();
                for emoji in chunk {
                    tiles.push(Surface(
                        SurfaceConfig {
                            color: th.primary_container,
                            shape_radius: th.shapes.medium,
                            modifier: Modifier::new().padding(Dp(4.0)),
                            ..Default::default()
                        },
                        move || {
                            Text(emoji.clone())
                                .type_style(th.typography.headline_medium)
                                .modifier(Modifier::new().padding(Dp(16.0)))
                        },
                    ));
                }
                rows.push(
                    Row(Modifier::new()
                        .fill_max_width()
                        .justify_content(JustifyContent::SPACE_EVENLY))
                    .with_children(tiles),
                );
            }
            centered(
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .align_items(AlignItems::CENTER)
                        .gap(Dp(16.0)),
                )
                .child((
                    Text(l10n::text("compare_these_emojis"))
                        .type_style(th.typography.body_large)
                        .font_weight(FontWeight::MEDIUM),
                    Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(rows),
                    Text(l10n::text("do_these_match_on_the_other_device"))
                        .type_style(th.typography.body_medium)
                        .color(th.on_surface_variant),
                )),
            )
        }
        VerifyPhase::Done => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                Surface(
                    SurfaceConfig {
                        color: th.primary_container,
                        shape_radius: Dp(500.0),
                        modifier: Modifier::new().size(
                            crate::theme::sizes::AVATAR_LARGE,
                            crate::theme::sizes::AVATAR_LARGE,
                        ),
                        ..Default::default()
                    },
                    move || {
                        Box(Modifier::new()
                            .fill_max_size()
                            .align_items(AlignItems::CENTER)
                            .justify_content(JustifyContent::CENTER))
                        .child(
                            Icon(Symbols::check_circle)
                                .size(Sp(40.0))
                                .color(th.on_primary_container),
                        )
                    },
                ),
                Text(l10n::text("verification_complete"))
                    .type_style(th.typography.title_large)
                    .font_weight(FontWeight::BOLD)
                    .color(th.primary),
            )),
        ),
        VerifyPhase::Failed => centered(
            Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                Text(l10n::text("verification_failed"))
                    .type_style(th.typography.body_large)
                    .text_align(TextAlign::Center),
                Text(l10n::text("you_can_cancel_and_try_again"))
                    .type_style(th.typography.body_medium)
                    .color(th.on_surface_variant)
                    .text_align(TextAlign::Center),
            )),
        ),
        VerifyPhase::Cancelled => centered(
            Text(l10n::text("verification_cancelled"))
                .type_style(th.typography.body_large)
                .text_align(TextAlign::Center),
        ),
    }
}
