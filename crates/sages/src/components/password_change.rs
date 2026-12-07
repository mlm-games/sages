use std::rc::Rc;

use repose_core::{prelude::*, text::IdentityVisualTransformation};
use repose_material::{Icon, material3::*};
use repose_ui::*;
use sages_core::PasswordChange;

use crate::{l10n, request::Request, store::Store, symbols::Symbols};

fn field(label: &str, value: Signal<String>, enabled: bool) -> View {
    let visible = (*remember(|| signal(false))).clone();
    let revealed = enabled && visible.get();
    OutlinedSecureTextField(
        Modifier::new().fill_max_width(),
        value.get(),
        move |text| value.set(text),
        OutlinedTextFieldConfig {
            label: Some(l10n::text(label)),
            enabled,
            visual_transformation: revealed.then(|| Rc::new(IdentityVisualTransformation) as _),
            trailing_icon: Some(IconButton(
                Icon(if revealed {
                    Symbols::visibility_off
                } else {
                    Symbols::visibility
                }),
                move || visible.set(!visible.get()),
                IconButtonConfig {
                    enabled,
                    ..Default::default()
                },
            )),
            ..Default::default()
        },
    )
}

pub fn dialog(store: Rc<Store>, state: Rc<DialogState>) -> View {
    let request = remember(Request::<PasswordChange>::new);
    let error = (*remember(|| signal(None::<String>))).clone();
    let current = (*remember(|| signal(String::new()))).clone();
    let replacement = (*remember(|| signal(String::new()))).clone();
    let confirmation = (*remember(|| signal(String::new()))).clone();
    let logout = (*remember(|| signal(true))).clone();
    if let Some(result) = request.take() {
        match result.as_deref() {
            Ok(PasswordChange::Changed) => {
                state.dismiss();
                crate::app::show_snackbar(l10n::text("password_changed"));
            }
            other => error.set(Some(l10n::text(match other {
                Ok(PasswordChange::WrongPassword) => "password_is_incorrect",
                Ok(PasswordChange::Unsupported) => "password_change_not_supported",
                Ok(PasswordChange::Rejected) => "password_rejected",
                _ => "password_change_failed",
            }))),
        }
    }
    if !state.is_visible() {
        if error.peek().is_some() {
            error.set(None);
        }
        if !current.peek().is_empty()
            || !replacement.peek().is_empty()
            || !confirmation.peek().is_empty()
        {
            current.set(String::new());
            replacement.set(String::new());
            confirmation.set(String::new());
        }
        return Spacer();
    }
    let new_password = replacement.get();
    let confirmed = confirmation.get();
    let active_user = store.active_user_id();
    let busy = request.pending();
    let too_short = new_password.chars().count() < 8;
    let can_submit = !busy
        && active_user.is_some()
        && !current.get().is_empty()
        && !too_short
        && new_password != current.get()
        && new_password == confirmed;
    let validation = if !new_password.is_empty() && too_short {
        Some("password_too_short")
    } else if !new_password.is_empty() && new_password == current.get() {
        Some("password_must_differ")
    } else if !confirmed.is_empty() && new_password != confirmed {
        Some("passwords_do_not_match")
    } else {
        None
    };
    let message = validation.map(l10n::text).or_else(|| error.get());
    let mut fields = vec![
        field("current_password", current.clone(), !busy),
        field("new_password", replacement.clone(), !busy),
        field("confirm_new_password", confirmation.clone(), !busy),
        Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).child((
            Checkbox(
                logout.get(),
                {
                    let logout = logout.clone();
                    move |checked| logout.set(checked)
                },
                CheckboxConfig {
                    enabled: !busy,
                    ..Default::default()
                },
            ),
            Text(l10n::text("sign_out_of_other_devices")),
        )),
    ];
    if let Some(message) = message {
        fields.push(Text(message).color(theme().error));
    }
    let dismiss = state.clone();
    let height = repose_core::locals::get_window_container_height();
    AlertDialog(
        state,
        Text(l10n::text("change_password")),
        repose_ui::scroll::ScrollArea(
            Modifier::new()
                .fill_max_width()
                .max_height(Dp((height - 180.0).max(80.0))),
            repose_ui::scroll::remember_scroll_state("password-change"),
            Column(Modifier::new().fill_max_width().gap(Dp(10.0))).with_children(fields),
        ),
        Button(
            Modifier::new(),
            move || {
                let Some(user) = active_user
                    .clone()
                    .filter(|_| can_submit && !request.pending())
                else {
                    return;
                };
                let password = current.get();
                let next = replacement.get();
                let logout_devices = logout.get();
                error.set(None);
                request.start(&store, move |core| async move {
                    core.change_password(user, password, next, logout_devices)
                        .await
                        .map_err(|_| sages_core::FfiError::Msg("Could not change password".into()))
                });
            },
            ButtonConfig {
                enabled: can_submit,
                ..Default::default()
            },
            || {
                Text(l10n::text(if busy {
                    "changing_password"
                } else {
                    "change_password"
                }))
            },
        ),
        Some(TextButton(
            Modifier::new(),
            move || dismiss.dismiss(),
            ButtonConfig {
                enabled: !busy,
                ..Default::default()
            },
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig::default(),
    )
}
